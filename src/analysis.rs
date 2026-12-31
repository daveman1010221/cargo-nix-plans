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

//! A package's analysis from its check plan (docs/plans/build-what-changed/analysis-per-plan.md, steps 2 and 3): each of
//! the package's own units linted by Clippy's driver, from its recorded call, in a derivation of its own (build-plan.nix,
//! `lint`), and the results joined here into the package's findings. A lint Clippy denies is a finding; so is a
//! dependency the package declares and does not use, which the compiler reports one target at a time and which is
//! unused only when every target of its kind given it says so (a normal dependency only a test uses is unused, as Cargo
//! itself judges it: it belongs among the dev-dependencies). This replaces `cargo clippy` and `cargo udeps` over the
//! whole workspace.

use crate::plan::{Plan, Unit};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// What kind of target a unit is, by which dependencies it is given: a library or program the normal ones, a test,
/// bench or example the dev-dependencies too, a build script the build-dependencies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Normal,
    Dev,
    Build,
}

/// The dependencies a package declares, by kind, by the names its code knows them by (a key with `-` as `_`, or its
/// rename), as the build reads them from its manifest.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Declared {
    #[serde(default)]
    pub normal: BTreeSet<String>,
    #[serde(default)]
    pub dev: BTreeSet<String>,
    #[serde(default)]
    pub build: BTreeSet<String>,
}

/// A lint Clippy (or the compiler) gave, at the line it names first, with that line's text (what names it in the
/// findings baseline, src/baseline.rs, as its number does not).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Diagnostic {
    pub level: String,
    pub code: String,
    pub message: String,
    pub file: String,
    pub line: u64,
    #[serde(default)]
    pub text: String,
}

/// What one unit's lint run said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnitResult {
    pub key: String,
    pub role: Role,
    pub externs: BTreeSet<String>,
    pub unused: BTreeSet<String>,
    pub diagnostics: Vec<Diagnostic>,
    pub status: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Unused {
    pub kind: Role,
    pub name: String,
}

/// A lint, and the unit it was found in.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Lint {
    pub unit: String,
    #[serde(flatten)]
    pub diagnostic: Diagnostic,
}

/// A feature set the package does not compile with (analysis-per-plan.md, step 3): its features (`(default)` for its
/// defaults, when it has no features) and the errors the compiler gave, none if it said nothing.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FailedCombination {
    pub features: String,
    pub errors: Vec<Diagnostic>,
}

/// A package's findings: its lints, its unused dependencies, the units whose run failed with nothing said, and the
/// feature sets it does not compile with.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Findings {
    pub package: String,
    pub lints: Vec<Lint>,
    pub unused: Vec<Unused>,
    pub failed: Vec<String>,
    #[serde(default)]
    pub combinations: Vec<FailedCombination>,
}

impl Findings {
    pub fn fails(&self) -> bool {
        !self.lints.is_empty()
            || !self.unused.is_empty()
            || !self.failed.is_empty()
            || !self.combinations.is_empty()
    }
}

/// A feature set judged from its units' runs (`runs`, each its exit and what it wrote): failed when any did not compile,
/// with every error any said; a set that compiled, warnings and all, is no finding.
pub fn combination_of(features: &str, runs: &[(i32, &str)]) -> Option<FailedCombination> {
    if runs.iter().all(|(status, _)| *status == 0) {
        return None;
    }
    let mut errors: Vec<Diagnostic> = runs
        .iter()
        .flat_map(|(_, text)| said_of(text).diagnostics)
        .filter(|d| d.level == "error")
        .collect();
    errors.sort();
    errors.dedup();
    Some(FailedCombination {
        features: features.to_string(),
        errors,
    })
}

/// A unit's role, from Cargo's call to it: a build script by its crate's name, a test by `--test`, and a test, bench
/// or example target by where its source lies in its crate.
pub fn role(u: &Unit) -> Role {
    if u.crate_name.starts_with("build_script_") {
        return Role::Build;
    }
    if u.args.iter().any(|a| a == "--test") {
        return Role::Dev;
    }
    let dir = u.crate_dir.trim_end_matches('/');
    let rel_dir = dir
        .strip_prefix(&format!("{}/", u.cwd.trim_end_matches('/')))
        .unwrap_or(dir);
    let source = u
        .args
        .iter()
        .find(|a| a.ends_with(".rs") && !a.starts_with('-'));
    let within = source.map(|s| {
        s.strip_prefix(&format!("{dir}/"))
            .or_else(|| s.strip_prefix(&format!("{rel_dir}/")))
            .unwrap_or(s)
    });
    match within.and_then(|s| s.split('/').next()) {
        Some("tests" | "benches" | "examples") => Role::Dev,
        _ => Role::Normal,
    }
}

/// The crates a unit is given, by the names its code knows them by (`--extern name=path`, or `--extern name`).
pub fn externs(u: &Unit) -> BTreeSet<String> {
    u.args
        .windows(2)
        .filter(|w| w[0] == "--extern")
        .map(|w| w[1].split('=').next().unwrap_or("").to_string())
        .filter(|n| !n.is_empty())
        .collect()
}

/// What a lint run wrote (rustc's JSON, one message a line): the lints it gave with a code, and the crates it was given
/// and did not use. Anything else, and anything not JSON, is passed over.
pub struct Said {
    pub diagnostics: Vec<Diagnostic>,
    pub unused: BTreeSet<String>,
}

pub fn said_of(text: &str) -> Said {
    #[derive(Deserialize)]
    struct Code {
        code: String,
    }
    #[derive(Deserialize)]
    struct Line {
        text: String,
    }
    #[derive(Deserialize)]
    struct Span {
        file_name: String,
        line_start: u64,
        #[serde(default)]
        is_primary: bool,
        #[serde(default)]
        text: Vec<Line>,
    }
    #[derive(Deserialize)]
    struct Message {
        #[serde(rename = "$message_type")]
        kind: String,
        #[serde(default)]
        message: String,
        #[serde(default)]
        code: Option<Code>,
        #[serde(default)]
        level: String,
        #[serde(default)]
        spans: Vec<Span>,
        #[serde(default)]
        unused_extern_names: Vec<String>,
    }
    let mut said = Said {
        diagnostics: Vec::new(),
        unused: BTreeSet::new(),
    };
    for m in text
        .lines()
        .filter_map(|l| serde_json::from_str::<Message>(l).ok())
    {
        match m.kind.as_str() {
            "unused_extern" => said.unused.extend(m.unused_extern_names),
            "diagnostic" if matches!(m.level.as_str(), "error" | "warning") => {
                let Some(code) = m.code else { continue };
                let span = m.spans.iter().find(|s| s.is_primary).or(m.spans.first());
                said.diagnostics.push(Diagnostic {
                    level: m.level,
                    code: code.code,
                    message: m.message,
                    file: span.map(|s| s.file_name.clone()).unwrap_or_default(),
                    line: span.map(|s| s.line_start).unwrap_or(0),
                    text: span
                        .and_then(|s| s.text.first())
                        .map(|l| l.text.clone())
                        .unwrap_or_default(),
                });
            }
            _ => {}
        }
    }
    said
}

/// A package's findings from its units' results: every lint, each declared dependency every target of its kind given it
/// says it did not use, and every unit whose run failed with no lint said; each in order, whatever the units' order.
/// A lint of `restricted` (Clippy's restriction lints Polar holds its code to, `restriction-lints.txt`) is a finding only
/// in the package's own code: its tests may unwrap and print, and its build script talks to Cargo by printing. A run that
/// failed for those alone failed for a lint that does not hold for it, not with nothing said.
/// A dependency of `by_feature` (`dependencies-by-feature.txt`) is given for what its features do, not for anything its
/// code names (the secrets tripwire, which every member's tests are given, named or not), so it is never unused.
pub fn findings(
    package: &str,
    declared: &Declared,
    units: &[UnitResult],
    restricted: &BTreeSet<String>,
    by_feature: &BTreeSet<Unused>,
) -> Findings {
    let holds =
        |u: &UnitResult, d: &Diagnostic| u.role == Role::Normal || !restricted.contains(&d.code);
    let mut lints: Vec<Lint> = units
        .iter()
        .flat_map(|u| {
            u.diagnostics
                .iter()
                .filter(move |d| holds(u, d))
                .map(|d| Lint {
                    unit: u.key.clone(),
                    diagnostic: d.clone(),
                })
        })
        .collect();
    lints.sort();
    lints.dedup();
    let mut unused = Vec::new();
    for (kind, names) in [
        (Role::Normal, &declared.normal),
        (Role::Dev, &declared.dev),
        (Role::Build, &declared.build),
    ] {
        for name in names {
            if by_feature.contains(&Unused {
                kind,
                name: name.clone(),
            }) {
                continue;
            }
            let given: Vec<&UnitResult> = units
                .iter()
                .filter(|u| u.role == kind && u.externs.contains(name))
                .collect();
            if !given.is_empty() && given.iter().all(|u| u.unused.contains(name)) {
                unused.push(Unused {
                    kind,
                    name: name.clone(),
                });
            }
        }
    }
    unused.sort();
    let mut failed: Vec<String> = units
        .iter()
        .filter(|u| u.status != 0 && u.diagnostics.is_empty())
        .map(|u| u.key.clone())
        .collect();
    failed.sort();
    Findings {
        package: package.to_string(),
        lints,
        unused,
        failed,
        combinations: Vec::new(),
    }
}

/// What the build gives `polar-build-plan analyse`: the package, its check plan, its declared dependencies, each of its
/// own units with the output of its lint run (`lints`, rustc's JSON, and `status`, the run's exit), and the restriction
/// lints its own code is held to.
#[derive(Debug, Clone, Deserialize)]
pub struct Input {
    pub package: String,
    pub plan: String,
    pub declared: Declared,
    pub units: BTreeMap<String, String>,
    /// The restriction lints the package's own code is held to.
    #[serde(default)]
    pub restricted: BTreeSet<String>,
    /// The dependencies given for their features, which no target need name (`dependencies-by-feature.txt`).
    #[serde(default)]
    pub by_feature: BTreeSet<Unused>,
    /// Each feature set the package is checked with, and each of its own units' check (`lints` and `status`).
    #[serde(default)]
    pub combinations: Vec<CombinationInput>,
}

/// A feature set as the build gives it: its features, its check plan, and each of the package's own units' check.
#[derive(Debug, Clone, Deserialize)]
pub struct CombinationInput {
    pub features: String,
    pub plan: String,
    pub units: BTreeMap<String, String>,
}

/// A package's findings from what the build gives (`Input`), reading its plan and each unit's output.
pub fn analyse(input: &Input) -> anyhow::Result<Findings> {
    use anyhow::Context;
    let plan: Plan =
        serde_json::from_slice(&std::fs::read(&input.plan).context("reading the check plan")?)
            .context("parsing the check plan")?;
    let by_key: BTreeMap<&str, &Unit> = plan.units.iter().map(|u| (u.key.as_str(), u)).collect();
    let mut results = Vec::new();
    for (key, output) in &input.units {
        let u = by_key
            .get(key.as_str())
            .with_context(|| format!("{key} is not a unit of the check plan"))?;
        let text = std::fs::read_to_string(format!("{output}/lints"))
            .with_context(|| format!("{output}/lints"))?;
        let status: i32 = std::fs::read_to_string(format!("{output}/status"))
            .with_context(|| format!("{output}/status"))?
            .trim()
            .parse()
            .with_context(|| format!("{output}/status is no exit status"))?;
        let said = said_of(&text);
        results.push(UnitResult {
            key: key.clone(),
            role: role(u),
            externs: externs(u),
            unused: said.unused,
            diagnostics: said.diagnostics,
            status,
        });
    }
    let mut found = findings(
        &input.package,
        &input.declared,
        &results,
        &input.restricted,
        &input.by_feature,
    );
    for c in &input.combinations {
        let mut runs = Vec::new();
        for output in c.units.values() {
            let text = std::fs::read_to_string(format!("{output}/lints"))
                .with_context(|| format!("{output}/lints"))?;
            let status: i32 = std::fs::read_to_string(format!("{output}/status"))
                .with_context(|| format!("{output}/status"))?
                .trim()
                .parse()
                .with_context(|| format!("{output}/status is no exit status"))?;
            runs.push((status, text));
        }
        let runs: Vec<(i32, &str)> = runs.iter().map(|(s, t)| (*s, t.as_str())).collect();
        found
            .combinations
            .extend(combination_of(&c.features, &runs));
    }
    found.combinations.sort();
    Ok(found)
}

/// What people read of a package's findings.
impl fmt::Display for Findings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for l in &self.lints {
            let d = &l.diagnostic;
            writeln!(
                f,
                "  {}:{}: {} [{}] {}",
                d.file, d.line, d.level, d.code, d.message
            )?;
        }
        for u in &self.unused {
            let kind = match u.kind {
                Role::Normal => "dependency",
                Role::Dev => "dev-dependency",
                Role::Build => "build-dependency",
            };
            writeln!(f, "  unused {kind} `{}`", u.name)?;
        }
        for k in &self.failed {
            writeln!(f, "  the lint run of {k} failed with nothing said")?;
        }
        for c in &self.combinations {
            writeln!(f, "  does not compile with the features {}", c.features)?;
            for d in &c.errors {
                writeln!(f, "    {}:{}: [{}] {}", d.file, d.line, d.code, d.message)?;
            }
        }
        if self.fails() {
            writeln!(
                f,
                "{}: {} lint(s), {} unused dependency(ies), {} failed run(s)",
                self.package,
                self.lints.len(),
                self.unused.len(),
                self.failed.len()
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
