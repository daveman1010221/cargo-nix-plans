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

//! What a recording must compile for real (docs/plans/build-what-changed/crate-derivations.md, step 12): only what a build
//! script's run needs, the script and what it is built with, as Cargo's unit graph of the same build says before it
//! starts. Everything else for the build machine (a proc macro that serves only crates for the target, and what it is
//! built on) is stood in for, as crates for the target are: the plan records each call, not what it made.
//!
//! A unit is known in the graph and in a call alike by its package, version, crate and features. Only a call the graph
//! knows and no run needs is stood in for: one it does not know, however that came about, is compiled for real, which
//! costs time and breaks nothing; and with no graph at all, every call is.

use serde::Deserialize;
use std::collections::BTreeSet;

/// A unit as both Cargo's unit graph and a call to rustc name it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, Deserialize)]
pub struct Unit {
    pub package: String,
    pub version: String,
    /// The crate's name as rustc is given it: the target's, `-` made `_`.
    pub crate_name: String,
    pub features: BTreeSet<String>,
}

#[derive(Deserialize)]
struct Graph {
    units: Vec<GraphUnit>,
}

#[derive(Deserialize)]
struct GraphUnit {
    pkg_id: String,
    target: Target,
    platform: Option<String>,
    mode: String,
    #[serde(default)]
    features: Vec<String>,
    dependencies: Vec<Dependency>,
}

#[derive(Deserialize)]
struct Target {
    name: String,
}

#[derive(Deserialize)]
struct Dependency {
    index: usize,
}

/// The package's name and version of a package id as Cargo's unit graph gives it: `<source>#<name>@<version>`, or
/// `<source>#<version>` where the name is the last part of the source's path, its query (a git source's `?tag=…`) aside.
fn name_and_version(pkg_id: &str) -> Option<(String, String)> {
    let (source, fragment) = pkg_id.rsplit_once('#')?;
    match fragment.split_once('@') {
        Some((name, version)) => Some((name.to_string(), version.to_string())),
        None => {
            let path = source.split_once('?').map_or(source, |(path, _)| path);
            let name = path.trim_end_matches('/').rsplit('/').next()?;
            let name = name.strip_suffix(".git").unwrap_or(name);
            Some((name.to_string(), fragment.to_string()))
        }
    }
}

/// What a recording is told of the build machine's units: every one the graph names, and those a build script's run needs.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, Deserialize)]
pub struct Needed {
    pub known: BTreeSet<Unit>,
    pub needed: BTreeSet<Unit>,
}

impl Needed {
    /// Whether the call compiling `unit` for the build machine is stood in for: the graph knows it, and no run needs it.
    pub fn stands_in(&self, unit: &Unit) -> bool {
        self.known.contains(unit) && !self.needed.contains(unit)
    }
}

/// The units for the build machine `graph` names, and those a build script's run needs, each run's own dependencies and
/// theirs; none of the runs themselves, which are not calls to rustc. `None` where the graph cannot be read.
pub fn of_graph(graph: &[u8]) -> Option<Needed> {
    let graph: Graph = serde_json::from_slice(graph).ok()?;
    let unit = |u: &GraphUnit| -> Option<Unit> {
        let (package, version) = name_and_version(&u.pkg_id)?;
        Some(Unit {
            package,
            version,
            crate_name: u.target.name.replace('-', "_"),
            features: u.features.iter().cloned().collect(),
        })
    };
    let mut known = BTreeSet::new();
    for u in &graph.units {
        if u.platform.is_none() && u.mode != "run-custom-build" {
            known.insert(unit(u)?);
        }
    }
    let mut seen = vec![false; graph.units.len()];
    let mut stack: Vec<usize> = graph
        .units
        .iter()
        .filter(|u| u.mode == "run-custom-build")
        .flat_map(|u| u.dependencies.iter().map(|d| d.index))
        .collect();
    let mut needed = BTreeSet::new();
    while let Some(i) = stack.pop() {
        let u = graph.units.get(i)?;
        if std::mem::replace(&mut seen[i], true) {
            continue;
        }
        stack.extend(u.dependencies.iter().map(|d| d.index));
        if u.platform.is_some() || u.mode == "run-custom-build" {
            continue;
        }
        needed.insert(unit(u)?);
    }
    Some(Needed { known, needed })
}

/// The unit a call to rustc compiles: its package and version as Cargo sets them in its environment, its crate, and the
/// features its `--cfg feature="…"` arguments name.
pub fn of_call(package: &str, version: &str, crate_name: &str, args: &[String]) -> Unit {
    let features = args
        .windows(2)
        .filter(|w| w[0] == "--cfg")
        .filter_map(|w| {
            w[1].strip_prefix("feature=\"")
                .and_then(|f| f.strip_suffix('"'))
                .map(str::to_string)
        })
        .collect();
    Unit {
        package: package.to_string(),
        version: version.to_string(),
        crate_name: crate_name.to_string(),
        features,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_id_names_its_package_and_version_either_way() {
        assert_eq!(
            name_and_version("registry+https://github.com/rust-lang/crates.io-index#libc@0.2.189"),
            Some(("libc".into(), "0.2.189".into()))
        );
        assert_eq!(
            name_and_version("path+file:///build/source/dep#0.1.0"),
            Some(("dep".into(), "0.1.0".into()))
        );
        assert_eq!(
            name_and_version("path+file:///build/source/a/b#other@1.2.3"),
            Some(("other".into(), "1.2.3".into()))
        );
        // A git source names its package by its path, its query aside (the judged analysis, 2026-12-11: getrandom's
        // build script was stood in for, the query read as part of its name).
        assert_eq!(
            name_and_version("git+https://github.com/rust-random/getrandom?tag=v0.3.3#0.3.3"),
            Some(("getrandom".into(), "0.3.3".into()))
        );
        assert_eq!(
            name_and_version("git+https://github.com/x/repo.git?branch=main#other@2.0.0"),
            Some(("other".into(), "2.0.0".into()))
        );
    }

    /// A graph of one build script's run, built with `bhelp`, and a proc macro `mac` no run needs.
    fn graph() -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({ "version": 1, "roots": [], "units": [
            { "pkg_id": "path+file:///ws/bhelp#0.1.0", "target": { "name": "bhelp" }, "platform": null,
              "mode": "build", "features": [], "dependencies": [] },
            { "pkg_id": "path+file:///ws/dep#0.1.0", "target": { "name": "build-script-build" }, "platform": null,
              "mode": "build", "features": [], "dependencies": [{ "index": 0 }] },
            { "pkg_id": "path+file:///ws/dep#0.1.0", "target": { "name": "build-script-build" }, "platform": null,
              "mode": "run-custom-build", "features": [], "dependencies": [{ "index": 1 }] },
            { "pkg_id": "path+file:///ws/mac#0.1.0", "target": { "name": "mac" }, "platform": null,
              "mode": "build", "features": [], "dependencies": [] },
        ]}))
        .unwrap()
    }

    // Only what the graph knows and no run needs is stood in for: a call it does not know, however it came to be
    // unknown (a package id read wrongly, a unit Cargo did not say), is compiled for real, which costs time and breaks
    // nothing.
    #[test]
    fn only_what_the_graph_knows_and_no_run_needs_is_stood_in_for() {
        let n = of_graph(&graph()).unwrap();
        let call = |package: &str, crate_name: &str| of_call(package, "0.1.0", crate_name, &[]);
        assert!(!n.stands_in(&call("bhelp", "bhelp")));
        assert!(!n.stands_in(&call("dep", "build_script_build")));
        assert!(n.stands_in(&call("mac", "mac")));
        assert!(
            !n.stands_in(&call("getrandom", "build_script_build")),
            "unknown: compiled"
        );
        assert!(
            !n.stands_in(&of_call("mac", "9.9.9", "mac", &[])),
            "another version: compiled"
        );
    }

    #[test]
    fn a_call_s_features_are_its_feature_cfgs() {
        let args: Vec<String> = [
            "--cfg",
            "feature=\"std\"",
            "--cfg",
            "docsrs",
            "--cfg",
            "feature=\"alloc\"",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            of_call("x", "1.0.0", "x", &args).features,
            ["alloc".to_string(), "std".to_string()]
                .into_iter()
                .collect()
        );
    }
}
