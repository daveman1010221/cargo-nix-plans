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

//! What a change will rebuild, and why (docs/plans/build-what-changed/crate-derivations.md, "Guard"): two inventories
//! of a build, the base's and the head's (build-plan.nix, each program's `inventory`, made when the build is evaluated,
//! nothing built), compared action by action. Every action whose derivation changed is given its reason: it is new in
//! Cargo's plan, Cargo's call to it changed, its source changed, it is built from a crate that changed, it is given a
//! build-script run that changed, or its build script changed. One with none of those is a leak, something reaching a
//! derivation that should not (as the order of a recording's parallel build once did), and fails the guard. A package
//! compiled with more sets of features than before (a split) is said, and refused by the committed feature lock rather
//! than here (src/lock.rs; the maintainer, 2026-11-30): a new set is signed off by committing the lock, whatever the
//! base.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// One program's inventory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inventory {
    pub units: BTreeMap<String, UnitEntry>,
    pub runs: BTreeMap<String, RunEntry>,
}

/// The inventories of every program a build makes, by program.
pub type Inventories = BTreeMap<String, Inventory>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitEntry {
    /// The derivation of its code.
    pub code: String,
    /// The derivation of its metadata, for a library.
    pub meta: Option<String>,
    /// A digest of Cargo's call to it (its arguments, environment, and directory).
    pub call: String,
    /// Its crate's own source.
    pub source: String,
    /// The units it is built from.
    pub deps: Vec<String>,
    /// The build-script runs it is given.
    pub runs: Vec<String>,
    /// `name@version`.
    pub package: String,
    #[serde(rename = "crate")]
    pub crate_name: String,
    pub features: Vec<String>,
    /// Compiled for the build machine.
    pub host: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunEntry {
    pub drv: String,
    pub call: String,
    pub source: String,
    /// The unit that compiled its script.
    pub script: String,
    pub runs: Vec<String>,
    pub package: String,
}

/// Why an action is rebuilt.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// It is new in Cargo's plan.
    New,
    /// Cargo's call to it changed.
    Call,
    /// Its own source changed.
    Source,
    /// It is built from this crate, which changed.
    BuiltFrom(String),
    /// It is given this build-script run, which changed.
    Given(String),
    /// Its build script changed.
    Script,
    /// Nothing that should reach it changed: a leak.
    Unexplained,
}

/// An action that will be rebuilt, the programs whose build has it, and why.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Rebuilt {
    /// `crate <name> (<package>)` or `run of <package>`.
    pub what: String,
    pub key: String,
    pub why: Why,
    pub programs: Vec<String>,
}

/// A package whose sets of features changed: a split when it now has more of them than it had. Said, never refused
/// here: the feature lock refuses a set it does not hold (src/lock.rs).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Features {
    pub package: String,
    pub host: bool,
    pub base: Vec<Vec<String>>,
    pub head: Vec<Vec<String>>,
}

impl Features {
    pub fn is_split(&self) -> bool {
        !self.base.is_empty() && self.head.len() > self.base.len()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Report {
    pub rebuilt: Vec<Rebuilt>,
    /// The programs a change rebuilds anything of.
    pub programs: Vec<String>,
    pub features: Vec<Features>,
}

impl Report {
    /// Whether the change breaks a rule: a rebuild nothing explains. A split is the feature lock's to refuse.
    pub fn fails(&self) -> bool {
        self.rebuilt.iter().any(|r| r.why == Why::Unexplained)
    }
}

/// The report for people: how much is rebuilt, by reason, and what breaks a rule.
impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "{} actions rebuild, in {} programs",
            self.rebuilt.len(),
            self.programs.len()
        )?;
        let mut by: BTreeMap<&str, Vec<&Rebuilt>> = BTreeMap::new();
        for x in &self.rebuilt {
            let reason = match &x.why {
                Why::New => "new in Cargo's plan",
                Why::Call => "Cargo's call to it changed",
                Why::Source => "its source changed",
                Why::BuiltFrom(_) => "built from a crate that changed",
                Why::Given(_) => "given a build-script run that changed",
                Why::Script => "its build script changed",
                Why::Unexplained => "NOTHING EXPLAINS IT (a leak)",
            };
            by.entry(reason).or_default().push(x);
        }
        for (reason, xs) in &by {
            writeln!(f, "  {reason}: {}", xs.len())?;
            for x in xs.iter().take(12) {
                let detail = match &x.why {
                    Why::BuiltFrom(c) => format!(", from {c}"),
                    Why::Given(p) => format!(", given {p}'s run"),
                    _ => String::new(),
                };
                writeln!(f, "    {}{detail} [{}]", x.what, x.programs.join(", "))?;
            }
            if xs.len() > 12 {
                writeln!(f, "    … and {} more", xs.len() - 12)?;
            }
        }
        for x in &self.features {
            let kind = if x.is_split() { "SPLIT" } else { "changed" };
            let side = if x.host {
                "for the build machine"
            } else {
                "for the target"
            };
            writeln!(
                f,
                "  features of {} {side} {kind}: {:?} -> {:?}",
                x.package, x.base, x.head
            )?;
        }
        if self.fails() {
            writeln!(f, "the guard refuses this change")?;
        }
        Ok(())
    }
}

fn unit_why(
    k: &str,
    h: &Inventory,
    b: Option<&Inventory>,
    changed: &dyn Fn(&str) -> bool,
    run_changed: &dyn Fn(&str) -> bool,
) -> Why {
    let u = &h.units[k];
    let Some(old) = b.and_then(|b| b.units.get(k)) else {
        return Why::New;
    };
    if old.call != u.call {
        return Why::Call;
    }
    if old.source != u.source {
        return Why::Source;
    }
    if let Some(d) = u.deps.iter().find(|d| changed(d)) {
        return Why::BuiltFrom(
            h.units
                .get(d.as_str())
                .map(|x| x.crate_name.clone())
                .unwrap_or_else(|| d.clone()),
        );
    }
    if let Some(r) = u.runs.iter().find(|r| run_changed(r)) {
        return Why::Given(
            h.runs
                .get(r.as_str())
                .map(|x| x.package.clone())
                .unwrap_or_else(|| r.clone()),
        );
    }
    Why::Unexplained
}

fn run_why(
    k: &str,
    h: &Inventory,
    b: Option<&Inventory>,
    changed: &dyn Fn(&str) -> bool,
    run_changed: &dyn Fn(&str) -> bool,
) -> Why {
    let r = &h.runs[k];
    let Some(old) = b.and_then(|b| b.runs.get(k)) else {
        return Why::New;
    };
    if old.call != r.call {
        return Why::Call;
    }
    if old.source != r.source {
        return Why::Source;
    }
    if changed(&r.script) {
        return Why::Script;
    }
    if let Some(o) = r.runs.iter().find(|o| run_changed(o)) {
        return Why::Given(
            h.runs
                .get(o.as_str())
                .map(|x| x.package.clone())
                .unwrap_or_else(|| o.clone()),
        );
    }
    Why::Unexplained
}

/// What the head rebuilds against the base, why, and how the packages' features moved.
pub fn guard(base: &Inventories, head: &Inventories) -> Report {
    // An action is one derivation, whichever programs share it: it is reported once, with every program it is in.
    let mut found: BTreeMap<(String, String), Rebuilt> = BTreeMap::new();
    let mut programs = BTreeSet::new();
    for (program, h) in head {
        let b = base.get(program);
        let changed = |k: &str| match (b.and_then(|b| b.units.get(k)), h.units.get(k)) {
            (Some(o), Some(n)) => o.code != n.code || o.meta != n.meta,
            (None, Some(_)) => true,
            _ => false,
        };
        let run_changed = |k: &str| match (b.and_then(|b| b.runs.get(k)), h.runs.get(k)) {
            (Some(o), Some(n)) => o.drv != n.drv,
            (None, Some(_)) => true,
            _ => false,
        };
        for (k, u) in &h.units {
            if !changed(k) {
                continue;
            }
            programs.insert(program.clone());
            let why = unit_why(k, h, b, &changed, &run_changed);
            let entry = found
                .entry((u.code.clone(), k.clone()))
                .or_insert_with(|| Rebuilt {
                    what: format!("crate {} ({})", u.crate_name, u.package),
                    key: k.clone(),
                    why,
                    programs: vec![],
                });
            entry.programs.push(program.clone());
        }
        for (k, r) in &h.runs {
            if !run_changed(k) {
                continue;
            }
            programs.insert(program.clone());
            let why = run_why(k, h, b, &changed, &run_changed);
            let entry = found
                .entry((r.drv.clone(), k.clone()))
                .or_insert_with(|| Rebuilt {
                    what: format!("run of {}", r.package),
                    key: k.clone(),
                    why,
                    programs: vec![],
                });
            entry.programs.push(program.clone());
        }
    }
    let mut rebuilt: Vec<Rebuilt> = found.into_values().collect();
    rebuilt.sort();
    Report {
        rebuilt,
        programs: programs.into_iter().collect(),
        features: features(base, head),
    }
}

/// Each package's sets of features across every program's crates (build scripts aside), for the target and for the
/// build machine apart, where they differ between base and head.
fn features(base: &Inventories, head: &Inventories) -> Vec<Features> {
    let sets = |all: &Inventories| {
        let mut m: BTreeMap<(String, bool), BTreeSet<Vec<String>>> = BTreeMap::new();
        for inv in all.values() {
            for u in inv
                .units
                .values()
                .filter(|u| !u.crate_name.starts_with("build_script_"))
            {
                m.entry((u.package.clone(), u.host))
                    .or_default()
                    .insert(u.features.clone());
            }
        }
        m
    };
    let (b, h) = (sets(base), sets(head));
    let mut out = Vec::new();
    for (key, hs) in &h {
        let bs = b.get(key).cloned().unwrap_or_default();
        if &bs != hs && !bs.is_empty() {
            out.push(Features {
                package: key.0.clone(),
                host: key.1,
                base: bs.into_iter().collect(),
                head: hs.iter().cloned().collect(),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests;
