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
use crate::guard::{Inventory, UnitEntry};

fn unit(package: &str, features: &[&str], host: bool) -> UnitEntry {
    UnitEntry {
        code: format!("{package}-code"),
        meta: None,
        call: "c".into(),
        source: format!("{package}-src"),
        deps: vec![],
        runs: vec![],
        package: package.into(),
        crate_name: package.split('@').next().unwrap().replace('-', "_"),
        features: features.iter().map(|f| f.to_string()).collect(),
        host,
    }
}

fn program(units: &[(&str, UnitEntry)]) -> Inventory {
    Inventory {
        units: units
            .iter()
            .map(|(k, u)| (k.to_string(), u.clone()))
            .collect(),
        runs: BTreeMap::new(),
    }
}

fn build() -> Inventories {
    [
        (
            "agent".to_string(),
            program(&[
                ("a", unit("serde@1", &["std"], false)),
                ("b", unit("serde@1", &["derive", "std"], true)),
                ("s", unit("serde@1", &["anything"], false)),
            ]),
        ),
        (
            "tool".to_string(),
            program(&[("a", unit("serde@1", &["std", "alloc"], false))]),
        ),
    ]
    .into_iter()
    .map(|(name, mut inv)| {
        // A build script's own unit carries no features of its package's: never part of the lock.
        if let Some(s) = inv.units.get_mut("s") {
            s.crate_name = "build_script_build".into();
        }
        (name, inv)
    })
    .collect()
}

#[test]
fn a_lock_holds_every_set_each_package_is_compiled_with_for_each_side_and_nothing_of_build_scripts()
{
    let lock = lock_of(&build());
    assert_eq!(lock.version, VERSION);
    assert_eq!(
        lock.target["serde@1"],
        BTreeSet::from([vec!["alloc".to_string(), "std".into()], vec!["std".into()]])
    );
    assert_eq!(
        lock.host["serde@1"],
        BTreeSet::from([vec!["derive".to_string(), "std".into()]])
    );
}

#[test]
fn a_build_its_own_lock_holds_is_not_refused() {
    let check = check(&lock_of(&build()), &build());
    assert!(!check.fails(), "{check}");
    assert!(check.unlocked.is_empty() && check.unused.is_empty());
}

#[test]
fn a_set_the_lock_does_not_hold_is_refused_naming_the_programs_that_compile_it() {
    let mut lock = lock_of(&build());
    lock.target
        .get_mut("serde@1")
        .unwrap()
        .remove(&vec!["alloc".to_string(), "std".into()]);
    let check = check(&lock, &build());
    assert!(check.fails());
    assert_eq!(
        check.unlocked,
        [Unlocked {
            package: "serde@1".into(),
            host: false,
            features: vec!["alloc".into(), "std".into()],
            programs: vec!["tool".into()],
        }]
    );
    assert!(check.to_string().contains("serde@1"), "{check}");
}

#[test]
fn a_package_new_to_the_build_is_refused_until_the_lock_holds_it() {
    let mut b = build();
    b.get_mut("agent")
        .unwrap()
        .units
        .insert("n".into(), unit("new@1", &[], false));
    let check = check(&lock_of(&build()), &b);
    assert_eq!(check.unlocked.len(), 1);
    assert_eq!(check.unlocked[0].package, "new@1");
}

#[test]
fn a_set_no_program_compiles_any_more_is_said_and_not_refused() {
    let mut lock = lock_of(&build());
    lock.host
        .insert("gone@1".into(), BTreeSet::from([vec!["x".to_string()]]));
    let check = check(&lock, &build());
    assert!(!check.fails());
    assert_eq!(
        check.unused,
        [("gone@1".to_string(), true, vec!["x".to_string()])]
    );
}

#[test]
fn a_lock_reads_back_as_written_and_one_of_another_version_is_refused() {
    let lock = lock_of(&build());
    assert_eq!(read(&written(&lock)), Ok(lock.clone()));
    let mut other = lock;
    other.version = VERSION + 1;
    assert!(read(&written(&other)).is_err());
    assert!(read("not a lock").is_err());
}
