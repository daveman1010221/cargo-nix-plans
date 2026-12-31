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

//! Properties of the feature lock (src/lock.rs; AGENTS.md, "Testing"): a build its own lock holds is never refused, a
//! set the lock lacks always is, the lock does not depend on the order programs are listed in, and it reads back as
//! written.

use cargo_nix_plans::guard::{Inventories, Inventory, UnitEntry};
use cargo_nix_plans::lock::{check, lock_of, read, written};
use proptest::prelude::*;
use std::collections::BTreeMap;

fn unit() -> impl Strategy<Value = UnitEntry> {
    (
        0u8..4,
        proptest::collection::vec(0u8..3, 0..3),
        any::<bool>(),
    )
        .prop_map(|(package, features, host)| UnitEntry {
            code: "d".into(),
            meta: None,
            call: "c".into(),
            source: "s".into(),
            deps: vec![],
            runs: vec![],
            package: format!("p{package}@1"),
            crate_name: format!("p{package}"),
            features: features.into_iter().map(|f| format!("f{f}")).collect(),
            host,
        })
}

fn inventories() -> impl Strategy<Value = Inventories> {
    proptest::collection::btree_map(
        "[a-d]",
        proptest::collection::btree_map("u[0-5]", unit(), 0..6).prop_map(|units| Inventory {
            units,
            runs: BTreeMap::new(),
        }),
        0..4,
    )
}

proptest! {
    /// A build is never refused by the lock written from it.
    #[test]
    fn a_build_its_own_lock_holds_is_never_refused(build in inventories()) {
        let c = check(&lock_of(&build), &build);
        prop_assert!(!c.fails(), "{c}");
        prop_assert!(c.unused.is_empty());
    }

    /// Checked against another build's lock, a build is refused exactly when it compiles a set that build did not, and
    /// each set refused is one it compiles and the other did not.
    #[test]
    fn a_build_is_refused_exactly_for_the_sets_the_lock_lacks(locked in inventories(), build in inventories()) {
        let lock = lock_of(&locked);
        let mine = lock_of(&build);
        let c = check(&lock, &build);
        let lacking: Vec<(String, bool, Vec<String>)> = [(&mine.target, false), (&mine.host, true)]
            .into_iter()
            .flat_map(|(side, host)| side.iter().flat_map(move |(p, sets)| sets.iter().map(move |s| (p.clone(), host, s.clone()))))
            .filter(|(p, host, s)| {
                let held = if *host { &lock.host } else { &lock.target };
                !held.get(p).is_some_and(|sets| sets.contains(s))
            })
            .collect();
        prop_assert_eq!(c.fails(), !lacking.is_empty());
        let mut refused: Vec<_> = c.unlocked.iter().map(|u| (u.package.clone(), u.host, u.features.clone())).collect();
        refused.sort();
        let mut lacking = lacking;
        lacking.sort();
        prop_assert_eq!(refused, lacking);
        prop_assert!(c.unlocked.iter().all(|u| !u.programs.is_empty()));
    }

    /// The lock is the same however the programs are named: it is of their crates, not of them.
    #[test]
    fn a_lock_does_not_depend_on_the_programs_names(build in inventories()) {
        let renamed: Inventories = build.values().enumerate().map(|(i, inv)| (format!("z{i}"), inv.clone())).collect();
        prop_assert_eq!(lock_of(&build), lock_of(&renamed));
    }

    /// A lock reads back as it is written.
    #[test]
    fn a_lock_reads_back_as_written(build in inventories()) {
        let lock = lock_of(&build);
        prop_assert_eq!(read(&written(&lock)), Ok(lock));
    }
}
