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

//! Properties of the join and the judgement of a build's tests (src/tested.rs; AGENTS.md, "Testing"): a package's
//! results do not depend on the order its runs, their events or its declarations come in; every test named has exactly
//! one result, so the totals add up to the tests named; a single failing test always fails the judgement, and is named
//! in it; the judgement fails exactly when a test failed, never finished or said it skipped undeclared, a run did not
//! end, or a declaration is stale; and results judged again, as written and read back, are judged the same. A read is
//! stale exactly when it names a binary the package has no run of.

use cargo_nix_plans::tested::{
    Declaration, Harness, Need, Outcome, Ran, Read, Results, SKIPPED, Target, join, judge, unread,
};
use proptest::prelude::*;
use std::collections::BTreeSet;

/// What became of one test in a run, as libtest would report it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fate {
    Passed,
    Failed,
    Ignored,
    /// Passed, having printed the skip helper's line.
    SaidSkipped,
    /// Started, and no result.
    Started,
    /// Listed only.
    Listed,
}

fn fate() -> impl Strategy<Value = Fate> {
    prop_oneof![
        4 => Just(Fate::Passed),
        1 => Just(Fate::Failed),
        1 => Just(Fate::Ignored),
        1 => Just(Fate::SaidSkipped),
        1 => Just(Fate::Started),
        1 => Just(Fate::Listed),
    ]
}

/// A run: its target, each of its tests' names (a small tree of paths) and fates, whether its suite ended, and how it
/// exited (0, as libtest exits when nothing failed; 101, when something did; or something else).
#[derive(Debug, Clone)]
struct Planned {
    target: Target,
    tests: Vec<(String, Fate)>,
    ended: bool,
    status: i32,
}

/// A test binary: the library's, or a program's or a test target's named by `names`; a program and a test target of
/// one name, or a test target named `lib`, are other binaries than each other and the library's.
fn target(names: &'static str) -> impl Strategy<Value = Target> {
    prop_oneof![
        1 => Just(Target::Lib),
        1 => Just(Target::Test("lib".into())),
        1 => names.prop_map(Target::Bin),
        3 => names.prop_map(Target::Test),
    ]
}

fn planned() -> impl Strategy<Value = Planned> {
    (
        target("[a-c]"),
        proptest::collection::btree_map("[a-c](::[a-c]){0,2}", fate(), 0..6),
        any::<bool>(),
        prop_oneof![Just(None), Just(Some(0)), Just(Some(101)), Just(Some(134))],
    )
        .prop_map(|(target, tests, ended, status)| {
            let failed = tests.values().any(|f| *f == Fate::Failed);
            Planned {
                target,
                tests: tests.into_iter().collect(),
                ended,
                // None: the exit libtest gives what its tests did.
                status: status.unwrap_or(if failed { 101 } else { 0 }),
            }
        })
}

/// The run's events and list, its events in the order `order` gives (a permutation's seed).
fn ran(p: &Planned, order: &[usize]) -> Ran {
    let mut events: Vec<String> = Vec::new();
    let mut list = String::new();
    for (name, fate) in &p.tests {
        list.push_str(&format!("{name}: test\n"));
        if *fate != Fate::Listed {
            events.push(format!(
                "{{ \"type\": \"test\", \"event\": \"started\", \"name\": \"{name}\" }}"
            ));
        }
        let result = match fate {
            Fate::Passed => Some(("ok", String::new())),
            Fate::SaidSkipped => Some(("ok", format!("{SKIPPED} a GPU\\n"))),
            Fate::Failed => Some(("failed", "assertion failed\\n".to_string())),
            Fate::Ignored => Some(("ignored", String::new())),
            Fate::Started | Fate::Listed => None,
        };
        if let Some((event, stdout)) = result {
            events.push(format!(
                "{{ \"type\": \"test\", \"name\": \"{name}\", \"event\": \"{event}\", \"exec_time\": 0.25, \"stdout\": \"{stdout}\" }}"
            ));
        }
    }
    if p.ended {
        events.push("{ \"type\": \"suite\", \"event\": \"ok\" }".to_string());
    }
    // Shuffled by the seeds: each event moved to the place its seed names among those left.
    let mut shuffled = Vec::new();
    for (i, seed) in order.iter().enumerate() {
        if events.is_empty() {
            break;
        }
        let at = (seed + i) % events.len();
        shuffled.push(events.remove(at));
    }
    shuffled.extend(events);
    Ran {
        target: p.target.clone(),
        harness: Harness::Libtest,
        status: p.status,
        events: shuffled.join("\n"),
        list,
        output: "what the run wrote".into(),
    }
}

/// Runs of distinct targets, as a package's are.
fn runs() -> impl Strategy<Value = Vec<Planned>> {
    proptest::collection::vec(planned(), 0..4).prop_map(|ps| {
        let mut seen = BTreeSet::new();
        ps.into_iter()
            .filter(|p| seen.insert(p.target.clone()))
            .collect()
    })
}

fn declarations() -> impl Strategy<Value = Vec<Declaration>> {
    proptest::collection::vec(
        (
            target("[a-d]"),
            proptest::collection::vec("[a-c](::[a-c]){0,1}", 0..2),
            prop_oneof![Just("neo4j"), Just("gpu")],
        )
            .prop_map(|(target, within, need)| Declaration {
                need: if need == "gpu" {
                    Need::Machine(need.into())
                } else {
                    Need::Service(need.into())
                },
                target,
                within,
            }),
        0..3,
    )
}

fn orders() -> impl Strategy<Value = Vec<usize>> {
    proptest::collection::vec(0usize..16, 0..16)
}

fn round_trip(r: &Results) -> Results {
    serde_json::from_str(&serde_json::to_string(r).unwrap()).unwrap()
}

proptest! {
    #[test]
    fn the_results_do_not_depend_on_the_order_anything_came_in(
        ps in runs(),
        declared in declarations(),
        a in orders(),
        b in orders(),
    ) {
        let first: Vec<Ran> = ps.iter().map(|p| ran(p, &a)).collect();
        let mut second: Vec<Ran> = ps.iter().map(|p| ran(p, &b)).collect();
        second.reverse();
        let mut declared_backwards = declared.clone();
        declared_backwards.reverse();
        prop_assert_eq!(join("p", &first, &declared), join("p", &second, &declared_backwards));
    }

    #[test]
    fn every_test_named_has_one_result_and_the_totals_add_up(ps in runs(), declared in declarations(), o in orders()) {
        let rs: Vec<Ran> = ps.iter().map(|p| ran(p, &o)).collect();
        let r = join("p", &rs, &declared);
        let named: usize = ps.iter().map(|p| p.tests.len()).sum();
        prop_assert_eq!(r.tests.len(), named);
        let t = judge(&[r]).totals;
        prop_assert_eq!(t.tests as usize, named);
        prop_assert_eq!(
            t.passed + t.failed + t.ignored + t.not_run + t.unfinished + t.said_skipped,
            t.tests
        );
    }

    #[test]
    fn a_single_failing_test_always_fails_the_judgement_and_is_named(
        ps in runs(),
        o in orders(),
        failing in "[a-c](::[a-c]){0,2}",
    ) {
        let mut rs: Vec<Ran> = ps.iter().map(|p| ran(p, &o)).collect();
        let one = Planned { target: Target::Test("z".into()), tests: vec![(failing.clone(), Fate::Failed)], ended: true, status: 101 };
        rs.push(ran(&one, &o));
        let j = judge(&[join("p", &rs, &[])]);
        prop_assert!(j.fails());
        prop_assert!(j.failing.iter().any(|(_, t)| t.target == Target::Test("z".into()) && t.name == failing && t.outcome == Outcome::Failed));
        let said = format!("p --test z {failing}: failed");
        prop_assert!(j.to_string().contains(&said));
    }

    #[test]
    fn the_judgement_fails_exactly_by_its_rules(ps in runs(), declared in declarations(), o in orders()) {
        let rs: Vec<Ran> = ps.iter().map(|p| ran(p, &o)).collect();
        let r = join("p", &rs, &declared);
        let declared_test = |target: &Target, name: &str| declared.iter().any(|d| d.covers(target, name));
        let failing_test = ps.iter().any(|p| p.tests.iter().any(|(n, f)| {
            !declared_test(&p.target, n)
                && matches!(f, Fate::Failed | Fate::SaidSkipped | Fate::Started | Fate::Listed)
        }));
        let unsound = ps.iter().any(|p| {
            let failed = p.tests.iter().any(|(_, f)| *f == Fate::Failed);
            !p.ended || ((p.status == 0) == failed)
        });
        let stale = declared.iter().any(|d| match ps.iter().find(|p| p.target == d.target) {
            None => true,
            Some(p) => d.within.iter().any(|w| !p.tests.iter().any(|(n, _)| cargo_nix_plans::tested::under(w, n))),
        });
        prop_assert_eq!(judge(std::slice::from_ref(&r)).fails(), failing_test || unsound || stale);
        prop_assert_eq!(r.fails(), failing_test || unsound || stale);
        // Every failing test is named, and nothing else is.
        let j = judge(std::slice::from_ref(&r));
        prop_assert_eq!(j.failing.len(), r.tests.iter().filter(|t| t.outcome.fails()).count());
    }

    #[test]
    fn results_judged_again_are_judged_the_same(ps in runs(), declared in declarations(), o in orders()) {
        let rs: Vec<Ran> = ps.iter().map(|p| ran(p, &o)).collect();
        let r = join("p", &rs, &declared);
        let back = round_trip(&r);
        prop_assert_eq!(&back, &r);
        let once = judge(std::slice::from_ref(&r));
        let again = judge(&[back]);
        prop_assert_eq!(&once, &again);
        // A passing set stays passing.
        if !once.fails() {
            prop_assert!(!again.fails());
        }
    }

    #[test]
    fn the_judgement_does_not_depend_on_the_order_of_packages(
        a in runs(), b in runs(), o in orders(),
    ) {
        let pa = join("a", &a.iter().map(|p| ran(p, &o)).collect::<Vec<_>>(), &[]);
        let pb = join("b", &b.iter().map(|p| ran(p, &o)).collect::<Vec<_>>(), &[]);
        prop_assert_eq!(judge(&[pa.clone(), pb.clone()]), judge(&[pb, pa]));
    }

    #[test]
    fn a_declared_test_is_never_judged_for_its_need_whatever_its_run_said(
        ps in runs(),
        declared in declarations(),
        o in orders(),
    ) {
        let rs: Vec<Ran> = ps.iter().map(|p| ran(p, &o)).collect();
        let r = join("p", &rs, &declared);
        let j = judge(std::slice::from_ref(&r));
        for t in &r.tests {
            let covering: Vec<&Declaration> =
                declared.iter().filter(|d| d.covers(&t.target, &t.name)).collect();
            if covering.is_empty() {
                prop_assert_eq!(t.need.clone(), None);
                prop_assert_ne!(t.outcome, Outcome::NotRun);
            } else {
                // Not run, with the need of a declaration that covers it, and never among what fails.
                prop_assert_eq!(t.outcome, Outcome::NotRun);
                prop_assert!(covering.iter().any(|d| Some(&d.need) == t.need.as_ref()), "{t:?}");
                prop_assert!(!j.failing.iter().any(|(_, f)| f.target == t.target && f.name == t.name));
            }
        }
        prop_assert_eq!(
            j.totals.not_run as usize,
            r.tests.iter().filter(|t| t.outcome == Outcome::NotRun).count()
        );
    }

    #[test]
    fn a_declaration_naming_no_test_always_fails_and_is_named(
        ps in runs(),
        o in orders(),
        need in prop_oneof![Just(Need::Service("neo4j".into())), Just(Need::Machine("nix".into()))],
        within in proptest::collection::vec("[a-c](::[a-c]){0,1}", 0..2),
    ) {
        // Every run passing: the stale declaration alone can fail the judgement.
        let ps: Vec<Planned> = ps
            .into_iter()
            .map(|mut p| {
                p.tests.iter_mut().for_each(|(_, f)| *f = Fate::Passed);
                p.ended = true;
                p.status = 0;
                p
            })
            .collect();
        let rs: Vec<Ran> = ps.iter().map(|p| ran(p, &o)).collect();
        // A binary no run is.
        let gone = Declaration { need, target: Target::Bin("gone".into()), within };
        let j = judge(&[join("p", &rs, std::slice::from_ref(&gone))]);
        prop_assert!(j.fails());
        prop_assert_eq!(j.stale.len(), 1);
        prop_assert_eq!(&j.stale[0].1.declaration, &gone);
        prop_assert!(j.to_string().contains("--bin gone, which is no test binary of the package"), "{j}");
    }

    #[test]
    fn a_read_is_stale_exactly_when_no_run_is_of_its_binary(
        ps in runs(),
        o in orders(),
        targets in proptest::collection::vec(target("[a-d]"), 0..4),
    ) {
        let rs: Vec<Ran> = ps.iter().map(|p| ran(p, &o)).collect();
        let reads: Vec<Read> = targets
            .into_iter()
            .map(|target| Read { target, paths: vec!["polar-projection/examples".into()] })
            .collect();
        let stale = unread(&rs, &reads);
        let expected: Vec<Read> = reads.iter().filter(|r| !ps.iter().any(|p| p.target == r.target)).cloned().collect();
        prop_assert_eq!(&stale, &expected);
        // Whatever order the reads come in, the same are stale.
        let mut backwards = reads.clone();
        backwards.reverse();
        let mut again = unread(&rs, &backwards);
        again.reverse();
        prop_assert_eq!(&again, &stale);
        // A stale read alone fails the judgement, and is named; none fails nothing that would pass.
        let mut r = join("p", &rs, &[]);
        let passing = !judge(std::slice::from_ref(&r)).fails();
        r.stale_reads = stale.clone();
        let j = judge(std::slice::from_ref(&r));
        prop_assert_eq!(r.fails(), !passing || !stale.is_empty());
        prop_assert_eq!(j.fails(), !passing || !stale.is_empty());
        for s in &stale {
            let said = format!("declared to read polar-projection/examples for {}, which is no test binary", s.target);
            prop_assert!(j.to_string().contains(&said), "{j}");
        }
        prop_assert_eq!(&round_trip(&r), &r);
    }

    #[test]
    fn a_target_reads_back_as_it_is_written(t in target("[a-z_-]{1,8}")) {
        prop_assert_eq!(t.to_string().parse::<Target>(), Ok(t.clone()));
        let json = serde_json::to_string(&t).unwrap();
        prop_assert_eq!(serde_json::from_str::<Target>(&json).unwrap(), t);
    }
}
