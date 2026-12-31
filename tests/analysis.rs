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

//! Properties of a package's analysis (src/analysis.rs; AGENTS.md, "Testing"): a declared dependency is reported unused
//! exactly when every target of its kind that is given it says it did not use it, unless it is given for its features
//! (`dependencies-by-feature.txt`); the findings do not depend on the
//! order the targets are listed in; a package fails exactly when something was found; and a restriction lint is a
//! finding exactly in the package's own code, any other lint wherever it is said.

use cargo_nix_plans::analysis::{
    Declared, Diagnostic, Role, UnitResult, Unused, combination_of, findings,
};
use proptest::prelude::*;
use std::collections::BTreeSet;

fn role() -> impl Strategy<Value = Role> {
    prop_oneof![Just(Role::Normal), Just(Role::Dev), Just(Role::Build)]
}

fn names() -> impl Strategy<Value = BTreeSet<String>> {
    proptest::collection::btree_set("[a-e]", 0..5)
}

fn units() -> impl Strategy<Value = Vec<UnitResult>> {
    proptest::collection::vec((role(), names(), names()), 0..6).prop_map(|us| {
        us.into_iter()
            .enumerate()
            .map(|(i, (role, given, unused))| UnitResult {
                key: format!("u{i}"),
                role,
                unused: unused.intersection(&given).cloned().collect(),
                externs: given,
                diagnostics: vec![],
                status: 0,
            })
            .collect()
    })
}

fn declared() -> impl Strategy<Value = Declared> {
    (names(), names(), names()).prop_map(|(normal, dev, build)| Declared { normal, dev, build })
}

// Dependencies given for their features: names of any kind, some declared, some not.
fn by_feature() -> impl Strategy<Value = BTreeSet<Unused>> {
    proptest::collection::btree_set(
        (role(), "[a-e]").prop_map(|(kind, name)| Unused { kind, name }),
        0..4,
    )
}

proptest! {
    #[test]
    fn a_dependency_is_unused_exactly_when_every_target_of_its_kind_given_it_says_so_unless_given_for_its_features(
        declared in declared(), units in units(), by_feature in by_feature()
    ) {
        let f = findings("p", &declared, &units, &BTreeSet::new(), &by_feature);
        for (kind, names) in [(Role::Normal, &declared.normal), (Role::Dev, &declared.dev), (Role::Build, &declared.build)] {
            for name in names {
                let given: Vec<_> = units.iter().filter(|u| u.role == kind && u.externs.contains(name)).collect();
                let featured = by_feature.contains(&Unused { kind, name: name.clone() });
                let unused = !featured && !given.is_empty() && given.iter().all(|u| u.unused.contains(name));
                let said = f.unused.iter().any(|x| x.kind == kind && &x.name == name);
                prop_assert_eq!(said, unused, "{:?} {}", kind, name);
            }
        }
    }

    #[test]
    fn the_findings_do_not_depend_on_the_order_of_the_targets(declared in declared(), units in units()) {
        let mut reversed = units.clone();
        reversed.reverse();
        prop_assert_eq!(findings("p", &declared, &units, &BTreeSet::new(), &BTreeSet::new()), findings("p", &declared, &reversed, &BTreeSet::new(), &BTreeSet::new()));
    }

    #[test]
    fn a_package_fails_exactly_when_something_was_found(declared in declared(), units in units()) {
        let f = findings("p", &declared, &units, &BTreeSet::new(), &BTreeSet::new());
        prop_assert_eq!(f.fails(), !f.unused.is_empty() || !f.lints.is_empty() || !f.failed.is_empty());
    }

    #[test]
    fn a_restriction_lint_is_found_exactly_in_the_package_own_code_and_any_other_lint_everywhere(
        said in proptest::collection::vec((role(), proptest::collection::btree_set("[a-d]", 0..4)), 0..6),
        restricted in proptest::collection::btree_set("[a-d]", 0..4),
    ) {
        let units: Vec<UnitResult> = said.iter().enumerate().map(|(i, (role, codes))| UnitResult {
            key: format!("u{i}"),
            role: *role,
            externs: BTreeSet::new(),
            unused: BTreeSet::new(),
            diagnostics: codes.iter().map(|c| Diagnostic {
                level: "error".into(), code: c.clone(), message: "m".into(), file: "f.rs".into(), line: 1, text: String::new(),
            }).collect(),
            status: if codes.is_empty() { 0 } else { 1 },
        }).collect();
        let f = findings("p", &Declared::default(), &units, &restricted, &BTreeSet::new());
        for u in &units {
            for d in &u.diagnostics {
                let expected = u.role == Role::Normal || !restricted.contains(&d.code);
                let reported = f.lints.iter().any(|l| l.unit == u.key && l.diagnostic.code == d.code);
                prop_assert_eq!(reported, expected, "{:?} {}", u.role, d.code);
            }
        }
        prop_assert!(f.failed.is_empty(), "every failed run here said something: {:?}", f.failed);
    }

    #[test]
    fn a_feature_set_fails_exactly_when_one_of_its_units_did_not_compile(
        statuses in proptest::collection::vec(prop_oneof![Just(0), Just(1), Just(101)], 0..6)
    ) {
        let runs: Vec<(i32, &str)> = statuses.iter().map(|s| (*s, "")).collect();
        prop_assert_eq!(combination_of("f", &runs).is_some(), statuses.iter().any(|s| *s != 0));
    }
}
