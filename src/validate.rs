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

//! Whether a plan is the build Cargo would make of the sources being built (docs/plans/build-what-changed/
//! crate-derivations.md, "Plans are kept"): Cargo's unit graph, which it gives without compiling anything, against the
//! plan. Each says, in its own words, every crate a build compiles (its package, its name and crate types, whether it
//! is for the build machine, its features, and what it is built from) and every build script it runs; the two must
//! name the same ones, as often. A plan's inputs are chosen to be what Cargo plans from; this catches one that missed
//! something, before anything is built from it.

use crate::plan::Plan;
use serde::Deserialize;
use std::collections::BTreeMap;

/// Cargo's unit graph (`cargo build --unit-graph -Z unstable-options`), as far as validating reads it.
#[derive(Debug, Deserialize)]
pub struct UnitGraph {
    pub version: u32,
    pub units: Vec<GraphUnit>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GraphUnit {
    pub pkg_id: String,
    pub target: GraphTarget,
    pub platform: Option<String>,
    pub mode: String,
    pub features: Vec<String>,
    pub dependencies: Vec<GraphDep>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GraphTarget {
    pub kind: Vec<String>,
    pub crate_types: Vec<String>,
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GraphDep {
    pub index: usize,
}

/// A crate's compile, said the same way from either side.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Compile {
    pub package: String,
    pub crate_name: String,
    pub crate_types: Vec<String>,
    pub for_build_machine: bool,
    pub features: Vec<String>,
    /// What it is built from, each by its package, crate name and whether it is for the build machine.
    pub deps: Vec<(String, String, bool)>,
}

/// A build script's run, said the same way from either side.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Run {
    pub package: String,
    pub features: Vec<String>,
}

/// What differs between Cargo's plan of a build and ours, each side's extra as `Debug` text.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Differences {
    pub only_cargo: Vec<String>,
    pub only_plan: Vec<String>,
}

impl Differences {
    pub fn is_empty(&self) -> bool {
        self.only_cargo.is_empty() && self.only_plan.is_empty()
    }
}

/// `name@version` from a package id: `registry+…#name@1.0`, or `path+file:///…/name#1.0` and
/// `git+https://…/name?tag=v1#1.0`, where the name is the last part of the URL's path.
pub fn package_of(pkg_id: &str) -> String {
    let (url, fragment) = pkg_id.rsplit_once('#').unwrap_or((pkg_id, ""));
    if fragment.contains('@') {
        fragment.to_string()
    } else {
        let path = url.split('?').next().unwrap_or(url);
        let name = path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or_default();
        format!("{name}@{fragment}")
    }
}

/// The crate's name as rustc is given it: the target's, `-` as `_`. A build script's target is `build-script-` and the
/// stem of its file, so its crate is `build_script_build`, or `build_script_main` for openssl-sys's build/main.rs.
fn crate_name_of(t: &GraphTarget) -> String {
    t.name.replace('-', "_")
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v.dedup();
    v
}

/// Cargo's unit graph, as compiles and runs.
pub fn from_graph(g: &UnitGraph) -> (Vec<Compile>, Vec<Run>) {
    let me = |u: &GraphUnit| {
        (
            package_of(&u.pkg_id),
            crate_name_of(&u.target),
            u.platform.is_none(),
        )
    };
    let mut compiles = Vec::new();
    let mut runs = Vec::new();
    for u in &g.units {
        if u.mode == "run-custom-build" {
            runs.push(Run {
                package: package_of(&u.pkg_id),
                features: sorted(u.features.clone()),
            });
            continue;
        }
        let mut deps: Vec<_> = u
            .dependencies
            .iter()
            .map(|d| &g.units[d.index])
            .filter(|d| d.mode != "run-custom-build")
            .map(me)
            .collect();
        deps.sort();
        deps.dedup();
        compiles.push(Compile {
            package: package_of(&u.pkg_id),
            crate_name: crate_name_of(&u.target),
            // A test is compiled into a harness whatever its target's kind, and the plan names it a test.
            crate_types: if u.mode == "test" {
                vec!["test".to_string()]
            } else {
                sorted(u.target.crate_types.clone())
            },
            for_build_machine: u.platform.is_none(),
            features: sorted(u.features.clone()),
            deps,
        });
    }
    compiles.sort();
    runs.sort();
    (compiles, runs)
}

fn package_in(env: &BTreeMap<String, String>) -> String {
    format!(
        "{}@{}",
        env.get("CARGO_PKG_NAME")
            .map(String::as_str)
            .unwrap_or_default(),
        env.get("CARGO_PKG_VERSION")
            .map(String::as_str)
            .unwrap_or_default()
    )
}

/// The plan, as compiles and runs.
pub fn from_plan(p: &Plan) -> (Vec<Compile>, Vec<Run>) {
    let units: BTreeMap<&str, _> = p.units.iter().map(|u| (u.key.as_str(), u)).collect();
    let mut compiles: Vec<Compile> = p
        .units
        .iter()
        .map(|u| {
            let mut deps: Vec<_> = u
                .deps
                .iter()
                .filter_map(|d| units.get(d.unit.as_str()))
                .map(|d| {
                    (
                        package_in(&d.env),
                        d.crate_name.clone(),
                        d.for_build_machine,
                    )
                })
                .collect();
            deps.sort();
            deps.dedup();
            Compile {
                package: package_in(&u.env),
                crate_name: u.crate_name.clone(),
                crate_types: sorted(u.crate_types.clone()),
                for_build_machine: u.for_build_machine,
                features: features_of(u),
                deps,
            }
        })
        .collect();
    // A run's features are its script's, as the script's compile says them: its environment says them only as Cargo
    // spells them for a build script (`CARGO_FEATURE_` and the feature in capitals).
    let scripts: BTreeMap<&str, Vec<String>> = p
        .units
        .iter()
        .map(|u| (u.key.as_str(), features_of(u)))
        .collect();
    let mut runs: Vec<Run> = p
        .runs
        .iter()
        .map(|r| Run {
            package: package_in(&r.env),
            features: scripts.get(r.script.as_str()).cloned().unwrap_or_default(),
        })
        .collect();
    compiles.sort();
    runs.sort();
    (compiles, runs)
}

/// The features a crate is compiled with: Cargo gives each as `--cfg feature="<name>"`.
fn features_of(u: &crate::plan::Unit) -> Vec<String> {
    sorted(
        u.args
            .windows(2)
            .filter(|w| w[0] == "--cfg")
            .filter_map(|w| {
                w[1].strip_prefix("feature=\"")
                    .and_then(|f| f.strip_suffix('"'))
                    .map(str::to_string)
            })
            .collect(),
    )
}

/// What one side has more often than the other, as text.
fn extra<T: Ord + Clone + std::fmt::Debug>(a: &[T], b: &[T]) -> Vec<String> {
    let mut left: BTreeMap<&T, i64> = BTreeMap::new();
    for x in a {
        *left.entry(x).or_default() += 1;
    }
    for x in b {
        *left.entry(x).or_default() -= 1;
    }
    left.into_iter()
        .filter(|(_, n)| *n > 0)
        .flat_map(|(x, n)| std::iter::repeat_n(format!("{x:?}"), n as usize))
        .collect()
}

/// Cargo's units, each the plan's test matched with: a check's unit graph drops whether a unit is a test (both are mode
/// `check`) and names it by its target's kind, a library's or a program's, where the plan names it a test. So each test
/// of the plan is matched with one of Cargo's units that agrees with it in all but that, a library or a program, which
/// is named a test in turn, from those the plan's other units do not match as they are; what is left unmatched differs
/// as any unit does. A plan of a program holds no test, and is compared as before.
fn matched_tests(mut cargo: Vec<Compile>, plan: &[Compile]) -> Vec<Compile> {
    let test = vec!["test".to_string()];
    let mut wanted: BTreeMap<&Compile, usize> = BTreeMap::new();
    for c in plan.iter().filter(|c| c.crate_types != test) {
        *wanted.entry(c).or_default() += 1;
    }
    let mut taken = vec![false; cargo.len()];
    for (i, c) in cargo.iter().enumerate() {
        if let Some(n) = wanted.get_mut(c).filter(|n| **n > 0) {
            *n -= 1;
            taken[i] = true;
        }
    }
    for t in plan.iter().filter(|c| c.crate_types == test) {
        let agrees = |c: &Compile| {
            (c.crate_types == ["lib"] || c.crate_types == ["bin"])
                && c.package == t.package
                && c.crate_name == t.crate_name
                && c.for_build_machine == t.for_build_machine
                && c.features == t.features
                && c.deps == t.deps
        };
        if let Some(i) = (0..cargo.len()).find(|&i| !taken[i] && agrees(&cargo[i])) {
            taken[i] = true;
            cargo[i].crate_types = test.clone();
        }
    }
    cargo.sort();
    cargo
}

/// Whether `plan` is the build Cargo's `graph` says, and what differs if not.
pub fn validate(plan: &Plan, graph: &UnitGraph) -> Differences {
    let (gc, gr) = from_graph(graph);
    let (pc, pr) = from_plan(plan);
    let gc = matched_tests(gc, &pc);
    let mut d = Differences {
        only_cargo: extra(&gc, &pc),
        only_plan: extra(&pc, &gc),
    };
    d.only_cargo.extend(extra(&gr, &pr));
    d.only_plan.extend(extra(&pr, &gr));
    d
}

#[cfg(test)]
mod tests;
