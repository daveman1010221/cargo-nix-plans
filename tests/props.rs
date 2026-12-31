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

//! Properties of the plan (AGENTS.md, "Testing"): a computed set is the same in any input order, and the plan's format
//! reads back as it was written.

use cargo_nix_plans::plan::{Plan, plan};
use cargo_nix_plans::record::Line;
use proptest::prelude::*;
use std::collections::BTreeMap;

fn env(pairs: &[(String, String)]) -> BTreeMap<String, String> {
    pairs.iter().cloned().collect()
}

/// A recording of `n` libraries in a chain, each depending on the one before as metadata, and a program linking the
/// last; each library with a build-script run when `scripted` says so.
fn recording(n: usize, scripted: &[bool]) -> Vec<Line> {
    let mut lines = Vec::new();
    for i in 0..n {
        let out = format!("/w/target/t/release/build/c{i}/h{i}/out");
        let mut e = vec![("CARGO_MANIFEST_DIR".to_string(), format!("/w/c{i}"))];
        if scripted.get(i).copied().unwrap_or(false) {
            let s = format!("/w/target/release/build/c{i}/s{i}/out");
            lines.push(Line::Compile {
                args: [
                    "--crate-name",
                    "build_script_build",
                    "--crate-type",
                    "bin",
                    "--emit=link",
                    "--out-dir",
                    &s,
                ]
                .iter()
                .map(|a| a.to_string())
                .collect(),
                cwd: "/w".into(),
                env: env(&e),
                compiled: true,
                manifest_dir_real: format!("/w/c{i}"),
            });
            let r = format!("/w/target/t/release/build/c{i}/r{i}/out");
            e.push(("OUT_DIR".to_string(), r.clone()));
            lines.push(Line::Run {
                script: format!("{s}/build_script_build.real"),
                args: vec![],
                cwd: format!("/w/c{i}"),
                env: env(&e),
                stdout: String::new(),
                status: 0,
                manifest_dir_real: format!("/w/c{i}"),
            });
        }
        let mut args: Vec<String> = [
            "--crate-name",
            &format!("c{i}"),
            "--crate-type",
            "lib",
            "--emit=metadata,link",
            "-C",
            &format!("extra-filename=-h{i}"),
            "--out-dir",
            &out,
            "--target",
            "t",
        ]
        .iter()
        .map(|a| a.to_string())
        .collect();
        if i > 0 {
            args.push("--extern".into());
            args.push(format!(
                "c{}=/w/target/t/release/build/c{}/h{}/out/libc{}-h{}.rmeta",
                i - 1,
                i - 1,
                i - 1,
                i - 1,
                i - 1
            ));
        }
        lines.push(Line::Compile {
            args,
            cwd: "/w".into(),
            env: env(&e),
            compiled: false,
            manifest_dir_real: format!("/w/c{i}"),
        });
    }
    lines
}

proptest! {
    #[test]
    fn a_plan_is_the_same_in_whatever_order_cargo_s_work_was_recorded(
        n in 1usize..8,
        scripted in proptest::collection::vec(any::<bool>(), 8),
        seed in any::<u64>(),
    ) {
        let lines = recording(n, &scripted);
        let mut shuffled = lines.clone();
        // A Fisher-Yates shuffle by the seed: the order a parallel build might have finished in.
        let mut s = seed;
        for i in (1..shuffled.len()).rev() {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            shuffled.swap(i, (s >> 33) as usize % (i + 1));
        }
        prop_assert_eq!(plan("/w", "/w/target", &lines).unwrap(), plan("/w", "/w/target", &shuffled).unwrap());
    }

    #[test]
    fn a_plan_reads_back_as_written(n in 1usize..8, scripted in proptest::collection::vec(any::<bool>(), 8)) {
        let p = plan("/w", "/w/target", &recording(n, &scripted)).unwrap();
        let text = serde_json::to_string(&p).unwrap();
        prop_assert_eq!(serde_json::from_str::<Plan>(&text).unwrap(), p);
    }
}

mod guarded {
    use cargo_nix_plans::guard::{Inventories, Inventory, UnitEntry, Why, guard};
    use proptest::prelude::*;
    use std::collections::{BTreeMap, BTreeSet};

    /// A program of `n` crates, crate i built from those of `edges` below it; each crate's derivation the digest of its
    /// source and its dependencies' derivations, as Nix's are.
    fn program(n: usize, edges: &[(usize, usize)], sources: &[String]) -> Inventory {
        let deps = |i: usize| -> Vec<usize> {
            let mut d: Vec<usize> = edges
                .iter()
                .filter(|(a, b)| *a == i && *b < i)
                .map(|(_, b)| *b)
                .collect();
            d.sort();
            d.dedup();
            d
        };
        let mut drv: Vec<String> = Vec::new();
        for (i, source) in sources.iter().enumerate().take(n) {
            let mut text = source.clone();
            for d in deps(i) {
                text.push('|');
                text.push_str(&drv[d]);
            }
            drv.push(format!("{:x}", md5_like(&text)));
        }
        Inventory {
            units: (0..n)
                .map(|i| {
                    (
                        format!("u{i}"),
                        UnitEntry {
                            code: drv[i].clone(),
                            meta: None,
                            call: "c".into(),
                            source: sources[i].clone(),
                            deps: deps(i).into_iter().map(|d| format!("u{d}")).collect(),
                            runs: vec![],
                            package: format!("p{i}@1"),
                            crate_name: format!("p{i}"),
                            features: vec![],
                            host: false,
                        },
                    )
                })
                .collect(),
            runs: BTreeMap::new(),
        }
    }

    /// A stand-in for a derivation's hash: any function of the inputs serves the property.
    fn md5_like(s: &str) -> u64 {
        s.bytes().fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ b as u64).wrapping_mul(0x100000001b3)
        })
    }

    proptest! {
        /// Whatever crates' sources change, what is rebuilt is exactly they and what is built from them, and each has
        /// its reason: no rebuild goes unexplained when only sources moved.
        #[test]
        fn a_change_rebuilds_exactly_what_depends_on_it_and_every_rebuild_has_its_reason(
            n in 1usize..12,
            edges in proptest::collection::vec((0usize..12, 0usize..12), 0..30),
            touched in proptest::collection::btree_set(0usize..12, 0..4),
        ) {
            let base_sources: Vec<String> = (0..n).map(|i| format!("s{i}")).collect();
            let head_sources: Vec<String> = (0..n).map(|i| if touched.contains(&i) { format!("s{i}'") } else { format!("s{i}") }).collect();
            let base: Inventories = [("p".to_string(), program(n, &edges, &base_sources))].into();
            let head: Inventories = [("p".to_string(), program(n, &edges, &head_sources))].into();
            let r = guard(&base, &head);
            prop_assert!(!r.fails(), "{r:?}");
            // Expected: the touched crates and, transitively, what is built from them.
            let mut expected: BTreeSet<usize> = touched.iter().copied().filter(|i| *i < n).collect();
            loop {
                let more: Vec<usize> = (0..n).filter(|i| !expected.contains(i)
                    && edges.iter().any(|(a, b)| a == i && *b < *i && expected.contains(b))).collect();
                if more.is_empty() { break; }
                expected.extend(more);
            }
            let got: BTreeSet<usize> = r.rebuilt.iter().map(|x| x.key[1..].parse().unwrap()).collect();
            prop_assert_eq!(got, expected);
            for x in &r.rebuilt {
                let i: usize = x.key[1..].parse().unwrap();
                if touched.contains(&i) { prop_assert_eq!(&x.why, &Why::Source); }
                else { prop_assert!(matches!(x.why, Why::BuiltFrom(_))); }
            }
        }
    }
}

/// A unit graph of `n` units, each of its own package: for the build machine or the target, a build script's run or a
/// compile, each depending on some of those before it.
fn unit_graph() -> impl Strategy<Value = Vec<(bool, bool, Vec<usize>)>> {
    (1usize..12).prop_flat_map(|n| {
        (0..n)
            .map(|i| {
                (
                    any::<bool>(),
                    any::<bool>(),
                    proptest::collection::btree_set(0..i.max(1), 0..=i.min(3)).prop_map(
                        move |deps| deps.into_iter().filter(|d| *d < i).collect::<Vec<_>>(),
                    ),
                )
            })
            .collect::<Vec<_>>()
    })
}

/// The graph as Cargo writes it, its units in the order `order` gives (a permutation of their indices).
fn graph_json(units: &[(bool, bool, Vec<usize>)], order: &[usize]) -> Vec<u8> {
    let at: Vec<usize> = {
        let mut at = vec![0; order.len()];
        for (pos, &i) in order.iter().enumerate() {
            at[i] = pos;
        }
        at
    };
    let written: Vec<serde_json::Value> = order
        .iter()
        .map(|&i| {
            let (host, run, deps) = &units[i];
            serde_json::json!({
                "pkg_id": format!("path+file:///ws/p{i}#0.1.0"),
                "target": { "name": format!("p{i}") },
                "platform": if *host { serde_json::Value::Null } else { serde_json::json!("x86_64-unknown-linux-musl") },
                "mode": if *run { "run-custom-build" } else { "build" },
                "features": [],
                "dependencies": deps.iter().map(|d| serde_json::json!({ "index": at[*d] })).collect::<Vec<_>>(),
            })
        })
        .collect();
    serde_json::to_vec(&serde_json::json!({ "version": 1, "units": written, "roots": [] })).unwrap()
}

proptest! {
    /// What a recording compiles for real is closed under what it is built from: a unit compiled for the build machine
    /// never depends on one stood in for, so no real compile finds an empty file where a dependency should be; and every
    /// compile a build script's run reaches is in it. Which units those are does not depend on the graph's order.
    #[test]
    fn what_a_recording_compiles_for_real_is_closed_and_needs_no_order(
        units in unit_graph(),
        seed in any::<u64>(),
    ) {
        use cargo_nix_plans::needed::of_graph;
        let identity: Vec<usize> = (0..units.len()).collect();
        let needed = of_graph(&graph_json(&units, &identity)).expect("a graph");
        let mut order = identity.clone();
        let mut s = seed;
        for i in (1..order.len()).rev() {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            order.swap(i, (s >> 33) as usize % (i + 1));
        }
        prop_assert_eq!(&needed, &of_graph(&graph_json(&units, &order)).expect("a graph"));
        let named = |i: usize| needed.needed.iter().any(|u| u.package == format!("p{i}"));
        let compile_for_the_machine = |i: usize| units[i].0 && !units[i].1;
        for (i, (_, run, deps)) in units.iter().enumerate() {
            // Each compile for the build machine a run depends on, directly or not, is compiled.
            if *run {
                let mut stack = deps.clone();
                let mut seen = std::collections::BTreeSet::new();
                while let Some(d) = stack.pop() {
                    if seen.insert(d) {
                        prop_assert!(!compile_for_the_machine(d) || named(d), "p{d}, which a run reaches");
                        stack.extend(units[d].2.iter().copied());
                    }
                }
            }
            // Every compile for the build machine is known; only those no run needs are stood in for.
            if compile_for_the_machine(i) {
                prop_assert!(needed.known.iter().any(|u| u.package == format!("p{i}")), "p{i} known");
            }
            // A compile in the set depends on nothing for the build machine outside it.
            if named(i) {
                prop_assert!(compile_for_the_machine(i), "p{i} is no compile for the build machine");
                for &d in deps {
                    prop_assert!(!compile_for_the_machine(d) || named(d), "p{i} depends on p{d}, stood in for");
                }
            }
        }
    }
}
