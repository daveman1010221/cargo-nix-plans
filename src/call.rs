/*
   ACE Tool

   Copyright 2026 Carnegie Mellon University.

   NO WARRANTY. THIS CARNEGIE MELLON UNIVERSITY AND SOFTWARE ENGINEERING INSTITUTE MATERIAL IS
   FURNISHED ON AN "AS-IS" BASIS. CARNEGIE MELLON UNIVERSITY MAKES NO WARRANTIES OF ANY KIND, EITHER
   EXPRESSED OR IMPLIED, AS TO ANY MATTER INCLUDING, BUT NOT LIMITED TO, WARRANTY OF FITNESS FOR
   PURPOSE OR MERCHANTABILITY, EXCLUSIVITY, OR RESULTS OBTAINED FROM USE OF THE MATERIAL. CARNEGIE
   MELLON UNIVERSITY DOES NOT MAKE ANY WARRANTY OF ANY KIND WITH RESPECT TO FREEDOM FROM PATENT,
   TRADEMARK, OR COPYRIGHT INFRINGEMENT.

   Licensed under a MIT (SEI)-style license, please see license.txt or contact
   permission@sei.cmu.edu for full terms.

   [DISTRIBUTION STATEMENT A] This material has been approved for public release and unlimited
   distribution.  Please see Copyright notice for non-US Government use and distribution.

   This Software includes and/or makes use of Third-Party Software each subject to its own license.

   DM26-0670
*/

//! A call Cargo makes to rustc, as recording reads it (docs/plans/build-what-changed/crate-derivations.md, "Record"):
//! which crate it compiles, where its outputs go and what they are called, what it emits, and for which target. Only
//! what recording needs is read, and the call itself is kept whole, as Cargo made it; a call that is not a compile
//! (Cargo asking rustc its version, or what a target's files are called) is one recording passes through.
//!
//! Read strictly: an option that takes a value and has none, a compile with no output directory, or an emit or crate
//! type this does not know is refused, so a call is never recorded half understood.

use std::fmt;

/// What a call to rustc is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    /// Not a compile: Cargo asking rustc about itself or a target (`-vV`, `--print`, the `___` probe).
    Query,
    /// A compile of one crate.
    Compile(Compile),
}

/// A compile of one crate, as far as recording reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compile {
    pub crate_name: String,
    pub out_dir: String,
    /// Cargo's suffix for the crate's files (`-<hash>`), empty where its build-directory layout gives none.
    pub extra_filename: String,
    pub emits: Vec<Emit>,
    pub crate_types: Vec<CrateType>,
    /// The target it compiles for; none for a compile for the build machine itself (a build script, a proc macro, and
    /// what they are built from).
    pub target: Option<String>,
    /// Whether rustc is asked to say, as it writes each output, that it has.
    pub artifact_messages: bool,
    /// The crate's root source file.
    pub source: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Emit {
    DepInfo,
    Metadata,
    Link,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrateType {
    Bin,
    Lib,
    Rlib,
    ProcMacro,
    Cdylib,
    Dylib,
    Staticlib,
    /// A test harness, compiled with `--test`: an executable, whatever kind its target is.
    Test,
}

/// An output a compile writes: its file's name in the output directory, and what made it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub file: String,
    pub emit: Emit,
}

/// Why a call could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotACall {
    #[error("`{0}` is given no value")]
    NoValue(String),
    #[error("a compile of `{0}` names no output directory")]
    NoOutDir(String),
    #[error("`{0}` is not an output rustc is known to emit")]
    UnknownEmit(String),
    #[error("`{0}` is not a crate type")]
    UnknownCrateType(String),
}

/// The value of `name` in `args`, as `name value` or `name=value`; the last one, as rustc takes it.
fn value<'a>(args: &'a [String], name: &str) -> Result<Option<&'a str>, NotACall> {
    let mut found = None;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == name {
            let v = args
                .get(i + 1)
                .ok_or_else(|| NotACall::NoValue(name.to_string()))?;
            found = Some(v.as_str());
            i += 2;
            continue;
        }
        if let Some(v) = a.strip_prefix(name).and_then(|rest| rest.strip_prefix('=')) {
            found = Some(v);
        }
        i += 1;
    }
    Ok(found)
}

/// Every value of `name` (`--crate-type` may be given more than once).
fn values<'a>(args: &'a [String], name: &str) -> Result<Vec<&'a str>, NotACall> {
    let mut found = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == name {
            found.push(
                args.get(i + 1)
                    .ok_or_else(|| NotACall::NoValue(name.to_string()))?
                    .as_str(),
            );
            i += 2;
            continue;
        }
        if let Some(v) = a.strip_prefix(name).and_then(|rest| rest.strip_prefix('=')) {
            found.push(v);
        }
        i += 1;
    }
    Ok(found)
}

/// The value of codegen option `key` (`-C key=value` or `-Ckey=value`), the last one.
fn codegen<'a>(args: &'a [String], key: &str) -> Result<Option<&'a str>, NotACall> {
    let mut found = None;
    let mut i = 0;
    while i < args.len() {
        let option = if args[i] == "-C" {
            let v = args
                .get(i + 1)
                .ok_or_else(|| NotACall::NoValue("-C".to_string()))?;
            i += 2;
            v.as_str()
        } else if let Some(v) = args[i].strip_prefix("-C").filter(|v| !v.is_empty()) {
            i += 1;
            v
        } else {
            i += 1;
            continue;
        };
        if let Some(v) = option
            .strip_prefix(key)
            .and_then(|rest| rest.strip_prefix('='))
        {
            found = Some(v);
        }
    }
    Ok(found)
}

/// Reads `args`, rustc's arguments as Cargo gave them (without rustc's own name).
pub fn read(args: &[String]) -> Result<Call, NotACall> {
    let Some(crate_name) = value(args, "--crate-name")? else {
        return Ok(Call::Query);
    };
    if crate_name == "___" || args.iter().any(|a| a.starts_with("--print")) {
        return Ok(Call::Query);
    }
    let out_dir =
        value(args, "--out-dir")?.ok_or_else(|| NotACall::NoOutDir(crate_name.to_string()))?;
    let emits = match value(args, "--emit")? {
        None => vec![Emit::Link],
        Some(list) => list
            .split(',')
            .map(|e| match e.split('=').next().unwrap_or_default() {
                "dep-info" => Ok(Emit::DepInfo),
                "metadata" => Ok(Emit::Metadata),
                "link" => Ok(Emit::Link),
                other => Err(NotACall::UnknownEmit(other.to_string())),
            })
            .collect::<Result<_, _>>()?,
    };
    let mut crate_types = Vec::new();
    for list in values(args, "--crate-type")? {
        for t in list.split(',') {
            crate_types.push(match t {
                "bin" => CrateType::Bin,
                "lib" => CrateType::Lib,
                "rlib" => CrateType::Rlib,
                "proc-macro" => CrateType::ProcMacro,
                "cdylib" => CrateType::Cdylib,
                "dylib" => CrateType::Dylib,
                "staticlib" => CrateType::Staticlib,
                other => return Err(NotACall::UnknownCrateType(other.to_string())),
            });
        }
    }
    // Given no type, rustc makes a test harness of a crate compiled with `--test`, and else an executable, its own
    // default (a test whose harness is its own, `harness = false`, is compiled so).
    if crate_types.is_empty() {
        crate_types.push(if args.iter().any(|a| a == "--test") {
            CrateType::Test
        } else {
            CrateType::Bin
        });
    }
    Ok(Call::Compile(Compile {
        crate_name: crate_name.to_string(),
        out_dir: out_dir.to_string(),
        extra_filename: codegen(args, "extra-filename")?
            .unwrap_or_default()
            .to_string(),
        emits,
        crate_types,
        target: value(args, "--target")?.map(str::to_string),
        artifact_messages: value(args, "--json")?
            .is_some_and(|j| j.split(',').any(|k| k == "artifacts")),
        source: args
            .iter()
            .find(|a| a.ends_with(".rs") && !a.starts_with('-'))
            .cloned(),
    }))
}

impl Compile {
    /// The files this compile writes in its output directory, as rustc names them on Linux.
    pub fn outputs(&self) -> Vec<Output> {
        let (name, extra) = (&self.crate_name, &self.extra_filename);
        let mut out = Vec::new();
        for emit in &self.emits {
            match emit {
                Emit::DepInfo => out.push(Output {
                    file: format!("{name}{extra}.d"),
                    emit: Emit::DepInfo,
                }),
                Emit::Metadata => out.push(Output {
                    file: format!("lib{name}{extra}.rmeta"),
                    emit: Emit::Metadata,
                }),
                Emit::Link => {
                    for t in &self.crate_types {
                        let file = match t {
                            CrateType::Bin | CrateType::Test => format!("{name}{extra}"),
                            CrateType::Lib | CrateType::Rlib => format!("lib{name}{extra}.rlib"),
                            CrateType::ProcMacro | CrateType::Cdylib | CrateType::Dylib => {
                                format!("lib{name}{extra}.so")
                            }
                            CrateType::Staticlib => format!("lib{name}{extra}.a"),
                        };
                        out.push(Output {
                            file,
                            emit: Emit::Link,
                        });
                    }
                }
            }
        }
        out
    }

    /// Whether this compile is for the build machine itself: what Cargo runs while building (build scripts, proc
    /// macros, and what they are built from), which recording compiles for real.
    pub fn for_the_build_machine(&self) -> bool {
        self.target.is_none()
    }

    /// Whether this compile makes a build script: Cargo names its crate `build_script_` and the stem of its file
    /// (`build_script_build` for build.rs, `build_script_main` for openssl-sys's build/main.rs).
    pub fn is_build_script(&self) -> bool {
        self.crate_name.starts_with("build_script_") && self.crate_types == [CrateType::Bin]
    }
}

impl fmt::Display for Emit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Emit::DepInfo => "dep-info",
            Emit::Metadata => "metadata",
            Emit::Link => "link",
        })
    }
}

#[cfg(test)]
mod tests;
