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

//! A plan: what a recording says Cargo would do, as actions (docs/plans/build-what-changed/crate-derivations.md, "Record"
//! and "Generate"). One unit for each crate Cargo compiles, with Cargo's call to rustc whole, and one run for each build
//! script Cargo runs; each says what it needs of the others: a dependency's metadata or its compiled code, and the
//! outputs of the build-script runs its call names.
//!
//! A plan is the same however the recording's parallel build happened to order Cargo's work: units and runs are sorted
//! by their keys, and a unit's dependencies by theirs. It holds nothing of Cargo's plumbing between it and the processes
//! it runs (the jobserver's descriptors, how many jobs it may run), which says nothing of what is built. And it refuses
//! a call that names, as a dependency, an output nothing in the recording made.

use crate::call::{self, Call, CrateType};
use crate::record::Line;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The plan's format; a change to it is a new version.
pub const VERSION: u32 = 2;

/// What Cargo passes the processes it runs to coordinate them, not to say what they build.
pub const PLUMBING: &[&str] = &["CARGO_MAKEFLAGS", "NUM_JOBS"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub version: u32,
    /// The workspace's root as it was recorded; every path under it is the workspace's.
    pub root: String,
    /// Cargo's target directory as it was recorded; a unit's key is its output directory under it.
    pub target_dir: String,
    pub units: Vec<Unit>,
    pub runs: Vec<Run>,
}

/// One crate Cargo compiles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unit {
    /// Its output directory under the target directory and its file's stem: Cargo's own identity for it.
    pub key: String,
    pub crate_name: String,
    pub crate_types: Vec<String>,
    /// Compiled for the build machine (build scripts, proc macros, and what they are built from).
    pub for_build_machine: bool,
    /// Cargo's call to rustc, whole, rustc's own name not among it.
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub cwd: String,
    pub out_dir: String,
    /// The files it writes in its output directory.
    pub outputs: Vec<String>,
    /// The crate's directory, as Cargo named it.
    pub crate_dir: String,
    pub deps: Vec<Dep>,
    /// The build-script runs whose output its call names (its OUT_DIR, a `DEP_*` variable, a `-L native=` directory),
    /// each by its key: what a build of it is given of them.
    pub runs: Vec<String>,
}

/// What a unit needs of another.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dep {
    pub unit: String,
    pub needs: Needs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Needs {
    /// Its metadata, which is all a library compiled against it needs.
    Metadata,
    /// Its compiled code: a program links it, and the compiler loads a proc macro.
    Code,
}

/// One run of a build script.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Run {
    /// `run:` and its output directory under the target directory.
    pub key: String,
    /// The unit that compiled the script.
    pub script: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub env: BTreeMap<String, String>,
    /// Its output directory (`OUT_DIR`), which the calls that need what it made name.
    pub out_dir: String,
    pub crate_dir: String,
    /// The other runs whose output it is pointed at (a dependency's `links` metadata, as `DEP_*` variables).
    pub runs: Vec<String>,
}

/// Why a recording does not make a plan.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotAPlan {
    #[error("a recorded call is not one recording can read: {0}")]
    Call(#[from] call::NotACall),
    #[error("a recorded line is not a compile: it has no crate")]
    NotACompile,
    #[error("`{0}` is not under the target directory `{1}`")]
    OutsideTarget(String, String),
    #[error("`{unit}` depends on `{path}`, which nothing in the recording made")]
    UnknownDependency { unit: String, path: String },
    #[error("a build script was run from `{0}`, which nothing in the recording compiled")]
    UnknownScript(String),
    #[error("a build-script run names no output directory")]
    NoOutDir,
    #[error("two units have the key `{0}`")]
    TwoUnits(String),
    #[error("a crate names no directory (CARGO_MANIFEST_DIR)")]
    NoCrateDir,
}

fn without_plumbing(env: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    env.iter()
        .filter(|(k, _)| !PLUMBING.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

fn relative(path: &str, base: &str) -> Option<String> {
    Path::new(path)
        .strip_prefix(base)
        .ok()
        .map(|p| p.to_string_lossy().to_string())
}

/// The plan a recording's lines make, for a workspace recorded at `root` with its target directory at `target_dir`.
pub fn plan(root: &str, target_dir: &str, lines: &[Line]) -> Result<Plan, NotAPlan> {
    let mut units = BTreeMap::new();
    let mut made = BTreeMap::new();
    let mut externs = BTreeMap::new();
    // The units whose call links what it compiles (`--emit` names `link`): a program a check only checks is not among them.
    let mut linked = BTreeSet::new();
    for line in lines {
        let Line::Compile { args, cwd, env, .. } = line else {
            continue;
        };
        let Call::Compile(c) = call::read(args)? else {
            return Err(NotAPlan::NotACompile);
        };
        let dir = relative(&c.out_dir, target_dir)
            .ok_or_else(|| NotAPlan::OutsideTarget(c.out_dir.clone(), target_dir.into()))?;
        let key = format!("{dir}/{}{}", c.crate_name, c.extra_filename);
        let crate_dir = env
            .get("CARGO_MANIFEST_DIR")
            .cloned()
            .ok_or(NotAPlan::NoCrateDir)?;
        let outputs: Vec<String> = c.outputs().into_iter().map(|o| o.file).collect();
        for f in &outputs {
            made.insert(format!("{}/{f}", c.out_dir), key.clone());
        }
        let ext: Vec<String> = args
            .windows(2)
            .filter(|w| w[0] == "--extern")
            .filter_map(|w| w[1].split_once('=').map(|(_, p)| p.to_string()))
            .collect();
        externs.insert(key.clone(), ext);
        if c.emits.contains(&call::Emit::Link) {
            linked.insert(key.clone());
        }
        // A test with a main of its own (`harness = false`) is compiled as a program, without `--test`; Cargo gives it,
        // as every integration test and bench, CARGO_TARGET_TMPDIR, and plans it as a test: so does the plan.
        let own_harness =
            c.crate_types == [CrateType::Bin] && env.contains_key("CARGO_TARGET_TMPDIR");
        let unit = Unit {
            key: key.clone(),
            crate_name: c.crate_name.clone(),
            crate_types: if own_harness {
                vec![crate_type(&CrateType::Test).to_string()]
            } else {
                c.crate_types
                    .iter()
                    .map(crate_type)
                    .map(str::to_string)
                    .collect()
            },
            for_build_machine: c.for_the_build_machine(),
            args: args.clone(),
            env: without_plumbing(env),
            cwd: cwd.clone(),
            out_dir: c.out_dir.clone(),
            outputs,
            crate_dir,
            deps: vec![],
            runs: vec![],
        };
        if units.insert(key.clone(), unit).is_some() {
            return Err(NotAPlan::TwoUnits(key));
        }
    }
    for (key, paths) in externs {
        let mut deps = BTreeSet::new();
        for path in paths {
            let unit = made.get(&path).ok_or_else(|| NotAPlan::UnknownDependency {
                unit: key.clone(),
                path: path.clone(),
            })?;
            let needs = if path.ends_with(".rmeta") {
                Needs::Metadata
            } else {
                Needs::Code
            };
            deps.insert(Dep {
                unit: unit.clone(),
                needs,
            });
        }
        units.get_mut(&key).expect("every extern is a unit's").deps = deps.into_iter().collect();
    }
    // An integration test that runs its package's programs (CARGO_BIN_EXE_<name>) is given them, as Cargo gives them, by
    // building each first: its unit graph names them among the test's dependencies, though no `--extern` does. Each is the
    // program of its package (its crate's directory) Cargo names CARGO_BIN_NAME, compiled as a program and linked: a check
    // names the test its programs all the same, and builds none of them, nor gives the test any.
    let programs: BTreeMap<(String, String), String> = units
        .values()
        .filter(|u| u.crate_types == ["bin"] && linked.contains(&u.key))
        .filter_map(|u| {
            let name = u.env.get("CARGO_BIN_NAME")?;
            Some(((u.crate_dir.clone(), name.clone()), u.key.clone()))
        })
        .collect();
    for u in units.values_mut() {
        let run: Vec<Dep> = u
            .env
            .keys()
            .filter_map(|k| k.strip_prefix("CARGO_BIN_EXE_"))
            .filter_map(|name| programs.get(&(u.crate_dir.clone(), name.to_string())))
            .map(|key| Dep {
                unit: key.clone(),
                needs: Needs::Code,
            })
            .collect();
        if !run.is_empty() {
            let mut deps: BTreeSet<Dep> = u.deps.drain(..).collect();
            deps.extend(run);
            u.deps = deps.into_iter().collect();
        }
    }
    let mut runs = BTreeMap::new();
    for line in lines {
        let Line::Run {
            script,
            args,
            cwd,
            env,
            ..
        } = line
        else {
            continue;
        };
        let compiled = made
            .get(script.strip_suffix(".real").unwrap_or(script))
            .ok_or_else(|| NotAPlan::UnknownScript(script.clone()))?;
        let out_dir = env.get("OUT_DIR").cloned().ok_or(NotAPlan::NoOutDir)?;
        let dir = relative(&out_dir, target_dir)
            .ok_or_else(|| NotAPlan::OutsideTarget(out_dir.clone(), target_dir.into()))?;
        let crate_dir = env
            .get("CARGO_MANIFEST_DIR")
            .cloned()
            .ok_or(NotAPlan::NoCrateDir)?;
        let key = format!("run:{dir}");
        runs.insert(
            key.clone(),
            Run {
                key,
                script: compiled.clone(),
                args: args.clone(),
                cwd: cwd.clone(),
                env: without_plumbing(env),
                out_dir,
                crate_dir,
                runs: vec![],
            },
        );
    }
    // What each call is given of the runs: those whose output directory it names, worked out once here rather than by
    // every build of the plan.
    let out_dirs: Vec<(String, String)> = runs
        .values()
        .map(|r: &Run| (r.key.clone(), r.out_dir.clone()))
        .collect();
    let naming = |own: Option<&str>, values: &mut dyn Iterator<Item = &String>| -> Vec<String> {
        let values: Vec<&String> = values.collect();
        out_dirs
            .iter()
            .filter(|(key, dir)| {
                Some(key.as_str()) != own && values.iter().any(|v| v.contains(dir.as_str()))
            })
            .map(|(key, _)| key.clone())
            .collect()
    };
    for u in units.values_mut() {
        u.runs = naming(None, &mut u.args.iter().chain(u.env.values()));
    }
    let named: BTreeMap<String, Vec<String>> = runs
        .values()
        .map(|r| (r.key.clone(), naming(Some(&r.key), &mut r.env.values())))
        .collect();
    for (key, n) in named {
        runs.get_mut(&key).expect("named from the runs").runs = n;
    }
    Ok(Plan {
        version: VERSION,
        root: root.into(),
        target_dir: target_dir.into(),
        units: units.into_values().collect(),
        runs: runs.into_values().collect(),
    })
}

fn crate_type(t: &CrateType) -> &'static str {
    match t {
        CrateType::Bin => "bin",
        CrateType::Lib => "lib",
        CrateType::Rlib => "rlib",
        CrateType::ProcMacro => "proc-macro",
        CrateType::Cdylib => "cdylib",
        CrateType::Dylib => "dylib",
        CrateType::Staticlib => "staticlib",
        CrateType::Test => "test",
    }
}

#[cfg(test)]
mod tests;
