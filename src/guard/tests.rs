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

use super::*;

fn unit(code: &str, source: &str, deps: &[&str], package: &str, features: &[&str]) -> UnitEntry {
    UnitEntry {
        code: code.into(),
        meta: None,
        call: "c".into(),
        source: source.into(),
        deps: deps.iter().map(|d| d.to_string()).collect(),
        runs: vec![],
        package: package.into(),
        crate_name: package.split('@').next().unwrap().replace('-', "_"),
        features: features.iter().map(|f| f.to_string()).collect(),
        host: false,
    }
}

/// lib, app built from it, and an unrelated crate.
fn program(lib_source: &str, lib_code: &str, app_code: &str) -> Inventory {
    Inventory {
        units: [
            (
                "lib".to_string(),
                unit(lib_code, lib_source, &[], "lib@1", &[]),
            ),
            (
                "app".to_string(),
                unit(app_code, "app-src", &["lib"], "app@1", &[]),
            ),
            (
                "other".to_string(),
                unit("other-drv", "other-src", &[], "other@1", &["a"]),
            ),
        ]
        .into(),
        runs: BTreeMap::new(),
    }
}

fn one(p: Inventory) -> Inventories {
    [("prog".to_string(), p)].into()
}

#[test]
fn nothing_changed_rebuilds_nothing() {
    let p = one(program("lib-src", "lib-drv", "app-drv"));
    let r = guard(&p, &p);
    assert!(r.rebuilt.is_empty() && r.programs.is_empty() && !r.fails());
}

#[test]
fn a_source_change_rebuilds_it_and_what_is_built_from_it_each_with_its_reason() {
    let base = one(program("lib-src", "lib-drv", "app-drv"));
    let head = one(program("lib-src-2", "lib-drv-2", "app-drv-2"));
    let r = guard(&base, &head);
    let why: BTreeMap<_, _> = r
        .rebuilt
        .iter()
        .map(|x| (x.key.as_str(), x.why.clone()))
        .collect();
    assert_eq!(why.get("lib"), Some(&Why::Source));
    assert_eq!(why.get("app"), Some(&Why::BuiltFrom("lib".into())));
    assert!(!why.contains_key("other"));
    assert_eq!(r.programs, ["prog"]);
    assert!(!r.fails());
}

#[test]
fn a_rebuild_nothing_explains_is_a_leak_and_fails() {
    let base = one(program("lib-src", "lib-drv", "app-drv"));
    // The app's derivation moved, and nothing it is made from did.
    let head = one(program("lib-src", "lib-drv", "app-drv-2"));
    let r = guard(&base, &head);
    assert_eq!(r.rebuilt.len(), 1);
    assert_eq!(r.rebuilt[0].why, Why::Unexplained);
    assert!(r.fails());
}

#[test]
fn a_shared_action_is_reported_once_with_every_program_that_has_it() {
    let base: Inventories = [
        ("a".to_string(), program("s", "l", "x")),
        ("b".to_string(), program("s", "l", "y")),
    ]
    .into();
    let head: Inventories = [
        ("a".to_string(), program("s2", "l2", "x2")),
        ("b".to_string(), program("s2", "l2", "y2")),
    ]
    .into();
    let r = guard(&base, &head);
    let lib: Vec<_> = r.rebuilt.iter().filter(|x| x.key == "lib").collect();
    assert_eq!(lib.len(), 1);
    assert_eq!(lib[0].programs, ["a", "b"]);
}

#[test]
fn a_package_built_with_another_set_of_features_in_one_program_is_a_split_said_and_left_to_the_lock()
 {
    let base: Inventories = [
        ("a".to_string(), program("s", "l", "x")),
        ("b".to_string(), program("s", "l", "y")),
    ]
    .into();
    let mut b2 = program("s", "l", "y");
    b2.units.get_mut("other").unwrap().features = vec!["a".into(), "b".into()];
    b2.units.get_mut("other").unwrap().code = "other-drv-2".into();
    b2.units.get_mut("other").unwrap().call = "c2".into();
    let head: Inventories = [
        ("a".to_string(), program("s", "l", "x")),
        ("b".to_string(), b2),
    ]
    .into();
    let r = guard(&base, &head);
    let f: Vec<_> = r
        .features
        .iter()
        .filter(|f| f.package == "other@1")
        .collect();
    assert_eq!(f.len(), 1);
    assert!(f[0].is_split());
    assert!(r.to_string().contains("SPLIT"), "{r}");
    // The feature lock refuses it (src/lock.rs, its tests), not the guard: a split signed off in the lock is no failure.
    assert!(!r.fails(), "{r:?}");
}

#[test]
fn a_package_whose_one_set_of_features_changes_everywhere_is_reported_not_failed() {
    let base = one(program("s", "l", "x"));
    let mut p = program("s", "l", "x");
    p.units.get_mut("other").unwrap().features = vec!["b".into()];
    p.units.get_mut("other").unwrap().code = "other-drv-2".into();
    p.units.get_mut("other").unwrap().call = "c2".into();
    let r = guard(&base, &one(p));
    assert_eq!(r.features.len(), 1);
    assert!(!r.features[0].is_split());
    assert!(!r.fails(), "{r:?}");
}
