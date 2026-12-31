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

/// libtest's own lines (`--format json --show-output --report-time`), as a run of the nightly toolchain wrote them
/// (2026-12-19): `t::a` passed printing, `t::b` failed an assertion, `t::c` is ignored, and `t::d` aborted the run.
const ABORTED: &str = r#"{ "type": "suite", "event": "started", "test_count": 4 }
{ "type": "test", "event": "started", "name": "t::a" }
{ "type": "test", "event": "started", "name": "t::b" }
{ "type": "test", "name": "t::a", "event": "ok", "exec_time": 0.000000952, "stdout": "hello a\nerr a\n" }
{ "type": "test", "event": "started", "name": "t::c" }
{ "type": "test", "name": "t::c", "event": "ignored" }
{ "type": "test", "event": "started", "name": "t::d" }
{ "type": "test", "name": "t::b", "event": "failed", "exec_time": 0.000023636, "stdout": "out b\n\nthread 't::b' panicked at src/lib.rs:4:41:\nassertion `left == right` failed\n" }
"#;

const LIST: &str = "t::a: test\nt::b: test\nt::c: test\nt::d: test\n";

fn ran(target: &str, status: i32, events: &str, list: &str) -> Ran {
    Ran {
        target: target.parse().unwrap(),
        harness: Harness::Libtest,
        status,
        events: events.into(),
        list: list.into(),
        output: String::new(),
    }
}

/// A run in which every test of `list` passed, and the suite ended.
fn passing(target: &str, names: &[&str]) -> Ran {
    let mut events = String::from("{ \"type\": \"suite\", \"event\": \"started\" }\n");
    let mut list = String::new();
    for n in names {
        events.push_str(&format!(
            "{{ \"type\": \"test\", \"event\": \"started\", \"name\": \"{n}\" }}\n\
             {{ \"type\": \"test\", \"name\": \"{n}\", \"event\": \"ok\", \"exec_time\": 0.5 }}\n"
        ));
        list.push_str(&format!("{n}: test\n"));
    }
    events.push_str("{ \"type\": \"suite\", \"event\": \"ok\", \"passed\": 1 }\n");
    ran(target, 0, &events, &list)
}

fn outcome(r: &Results, name: &str) -> Outcome {
    r.tests
        .iter()
        .find(|t| t.name == name)
        .unwrap_or_else(|| panic!("no test {name} in {r:?}"))
        .outcome
}

#[test]
fn a_run_that_aborted_names_its_failure_and_what_never_finished() {
    let r = join("p", &[ran("--lib", 134, ABORTED, LIST)], &[]);
    assert_eq!(outcome(&r, "t::a"), Outcome::Passed);
    assert_eq!(outcome(&r, "t::b"), Outcome::Failed);
    assert_eq!(outcome(&r, "t::c"), Outcome::Ignored);
    assert_eq!(outcome(&r, "t::d"), Outcome::Unfinished);
    let b = r.tests.iter().find(|t| t.name == "t::b").unwrap();
    assert!(b.output.as_deref().unwrap().contains("assertion"), "{b:?}");
    assert_eq!(b.time, Some(0.000023636));
    // A passing test's output is not kept.
    assert_eq!(
        r.tests.iter().find(|t| t.name == "t::a").unwrap().output,
        None
    );
    assert!(!r.runs[0].sound, "the suite never ended");
    assert!(r.fails());
}

#[test]
fn a_run_whose_every_test_passed_and_whose_suite_ended_passes() {
    let r = join("p", &[passing("--lib", &["a", "b::c"])], &[]);
    assert!(!r.fails(), "{r:?}");
    assert_eq!(r.tests.len(), 2);
    assert!(r.runs[0].sound);
    let j = judge(&[r]);
    assert!(!j.fails());
    assert_eq!(j.totals.passed, 2);
}

#[test]
fn a_test_listed_and_never_reported_never_finished() {
    let mut run = passing("--lib", &["a"]);
    run.list.push_str("b: test\n");
    let r = join("p", &[run], &[]);
    assert_eq!(outcome(&r, "b"), Outcome::Unfinished);
    assert!(r.fails());
}

#[test]
fn an_exit_that_disagrees_with_the_tests_is_a_run_that_did_not_end_well() {
    // Every test passed, and the binary exited 1 after (a destructor's panic, say).
    let mut run = passing("--lib", &["a"]);
    run.status = 1;
    run.output = "thread 'main' panicked in a destructor".into();
    let r = join("p", &[run], &[]);
    assert_eq!(outcome(&r, "a"), Outcome::Passed);
    assert!(!r.runs[0].sound);
    assert_eq!(
        r.runs[0].output.as_deref(),
        Some("thread 'main' panicked in a destructor")
    );
    assert!(r.fails());
}

#[test]
fn a_binary_that_did_not_start_its_harness_did_not_end_well() {
    // `-Z unstable-options` refused, say: no event at all.
    let r = join("p", &[ran("--lib", 101, "", "")], &[]);
    assert!(r.tests.is_empty());
    assert!(!r.runs[0].sound);
    assert!(judge(&[r]).fails());
}

#[test]
fn a_binary_with_its_own_harness_is_one_test_passing_when_it_exits_0() {
    let own = |status| Ran {
        target: Target::Test("worker".into()),
        harness: Harness::Own,
        status,
        events: String::new(),
        list: String::new(),
        output: "the worker's own report".into(),
    };
    let r = join("p", &[own(0)], &[]);
    assert_eq!(outcome(&r, "worker"), Outcome::Passed);
    assert!(!r.fails());
    let r = join("p", &[own(101)], &[]);
    assert_eq!(outcome(&r, "worker"), Outcome::Failed);
    assert_eq!(
        r.tests[0].output.as_deref(),
        Some("the worker's own report")
    );
    assert!(r.fails());
}

#[test]
fn a_test_that_said_it_skipped_fails_unless_it_is_declared() {
    let events = format!(
        "{{ \"type\": \"test\", \"name\": \"gpu::kernels\", \"event\": \"ok\", \"stdout\": \"looking\\n{SKIPPED} a GPU\\n\" }}\n\
         {{ \"type\": \"suite\", \"event\": \"ok\" }}\n"
    );
    let r = join(
        "p",
        &[ran("--test kernels", 0, &events, "gpu::kernels: test\n")],
        &[],
    );
    assert_eq!(outcome(&r, "gpu::kernels"), Outcome::SaidSkipped);
    assert!(r.fails());
    let j = judge(&[r]);
    assert!(j.to_string().contains("said it skipped (a GPU)"), "{j}");

    let gpu = Declaration {
        need: Need::Machine("gpu".into()),
        target: Target::Test("kernels".into()),
        within: vec!["gpu".into()],
    };
    let r = join(
        "p",
        &[ran("--test kernels", 0, &events, "gpu::kernels: test\n")],
        std::slice::from_ref(&gpu),
    );
    assert_eq!(outcome(&r, "gpu::kernels"), Outcome::NotRun);
    assert_eq!(r.tests[0].need, Some(Need::Machine("gpu".into())));
    assert!(!r.fails(), "{r:?}");
}

#[test]
fn a_declared_test_is_not_run_and_named_with_its_need() {
    let graph = Declaration {
        need: Need::Service("neo4j".into()),
        target: Target::Test("graph_write".into()),
        within: vec![],
    };
    let run = Ran {
        target: Target::Test("graph_write".into()),
        harness: Harness::Libtest,
        status: 0,
        // Skipped by the run, as T3's `--skip` does: listed, never reported.
        events: "{ \"type\": \"suite\", \"event\": \"ok\" }\n".into(),
        list: "writes: test\nreads::back: test\n".into(),
        output: String::new(),
    };
    let r = join("lib", &[run], &[graph]);
    assert!(
        r.tests.iter().all(|t| t.outcome == Outcome::NotRun),
        "{r:?}"
    );
    assert!(!r.fails());
    let j = judge(&[r]);
    assert_eq!(j.totals.not_run, 2);
    assert_eq!(j.not_run.get("service neo4j"), Some(&2));
    assert!(
        j.to_string()
            .contains("not run, needing service neo4j: 2 test(s)"),
        "{j}"
    );
}

#[test]
fn a_declaration_that_names_no_test_is_stale() {
    let run = passing("--lib", &["graph::writes", "graphs"]);
    let d = |target: &str, within: &[&str]| Declaration {
        need: Need::Service("neo4j".into()),
        target: target.parse().unwrap(),
        within: within.iter().map(|w| w.to_string()).collect(),
    };
    // A binary the package does not have.
    let r = join("p", std::slice::from_ref(&run), &[d("--test gone", &[])]);
    assert_eq!(r.stale.len(), 1);
    assert_eq!(r.stale[0].prefix, None);
    assert!(r.fails());
    // A prefix no test is under: `graph` covers `graph::writes`, never `graphs`; `graph::reads` covers nothing.
    let r = join(
        "p",
        std::slice::from_ref(&run),
        &[d("--lib", &["graph", "graph::reads"])],
    );
    assert_eq!(
        r.stale.iter().map(|s| s.prefix.clone()).collect::<Vec<_>>(),
        vec![Some("graph::reads".to_string())]
    );
    assert_eq!(outcome(&r, "graph::writes"), Outcome::NotRun);
    assert_eq!(outcome(&r, "graphs"), Outcome::Passed);
}

#[test]
fn a_prefix_is_a_path_not_a_substring() {
    assert!(under("a", "a"));
    assert!(under("a", "a::b"));
    assert!(under("a::b", "a::b::c"));
    assert!(!under("a", "ab"));
    assert!(!under("a::b", "a"));
    assert!(!under("b", "a::b"));
}

#[test]
fn a_timeout_warning_is_no_result() {
    let events = "{ \"type\": \"test\", \"event\": \"started\", \"name\": \"slow\" }\n\
                  { \"type\": \"test\", \"event\": \"timeout\", \"name\": \"slow\" }\n\
                  { \"type\": \"test\", \"name\": \"slow\", \"event\": \"ok\" }\n\
                  { \"type\": \"suite\", \"event\": \"ok\" }\n";
    let r = join("p", &[ran("--lib", 0, events, "slow: test\n")], &[]);
    assert_eq!(outcome(&r, "slow"), Outcome::Passed);
    assert!(!r.fails());
}

#[test]
fn the_judgement_names_every_failing_test_with_what_it_printed() {
    let a = join("a", &[ran("--lib", 134, ABORTED, LIST)], &[]);
    let b = join("b", &[passing("--lib", &["x"])], &[]);
    let j = judge(&[b, a]);
    let text = j.to_string();
    assert!(text.contains("  a --lib t::b: failed\n"), "{text}");
    assert!(
        text.contains("      assertion `left == right` failed\n"),
        "{text}"
    );
    assert!(text.contains("  a --lib t::d: never finished\n"), "{text}");
    assert!(
        text.contains("  a --lib: the run did not end as its harness ends one (exit 134)"),
        "{text}"
    );
    assert!(
        text.ends_with(
            "tests: 5 in 2 run(s) of 2 package(s): 2 passed, 1 failed, 1 ignored, 0 not run, 1 unfinished, \
             0 said they skipped; 1 run(s) did not end, 0 stale declaration(s)\n"
        ),
        "{text}"
    );
    assert!(j.fails());
}

#[test]
fn results_read_back_as_they_were_written() {
    let r = join("a", &[ran("--lib", 134, ABORTED, LIST)], &[]);
    let back: Results = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
    assert_eq!(back, r);
}

#[test]
fn a_run_is_read_from_what_its_derivation_kept() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("events.jsonl"), ABORTED).unwrap();
    std::fs::write(dir.path().join("list"), LIST).unwrap();
    std::fs::write(dir.path().join("status"), "134\n").unwrap();
    let input = Input {
        package: "p".into(),
        runs: vec![RunInput {
            target: Target::Lib,
            harness: Harness::Libtest,
            out: dir.path().to_string_lossy().into(),
        }],
        declared: vec![],
        reads: vec![],
    };
    let r = tested(&input).unwrap();
    assert_eq!(r, join("p", &[ran("--lib", 134, ABORTED, LIST)], &[]));
    // A run with no exit status was not kept whole: an error, never a result.
    std::fs::remove_file(dir.path().join("status")).unwrap();
    assert!(tested(&input).is_err());
}

#[test]
fn of_two_results_of_one_test_the_failing_one_is_kept_whichever_came_first() {
    let ok = "{ \"type\": \"test\", \"name\": \"a\", \"event\": \"ok\" }";
    let failed =
        "{ \"type\": \"test\", \"name\": \"a\", \"event\": \"failed\", \"stdout\": \"no\" }";
    let end = "{ \"type\": \"suite\", \"event\": \"failed\" }";
    for events in [
        format!("{ok}\n{failed}\n{end}\n"),
        format!("{failed}\n{ok}\n{end}\n"),
    ] {
        let r = join("p", &[ran("--lib", 101, &events, "a: test\n")], &[]);
        assert_eq!(outcome(&r, "a"), Outcome::Failed);
        assert_eq!(r.tests[0].output.as_deref(), Some("no"));
        assert!(r.runs[0].sound);
    }
}

#[test]
fn a_library_and_a_test_file_named_lib_are_two_binaries() {
    // cassini-tracing has src/lib.rs and tests/lib.rs: named as Cargo selects them, their tests stay apart.
    let lib = passing("--lib", &["a"]);
    let mut file = ran("--test lib", 101, "", "a: test\n");
    file.events = "{ \"type\": \"test\", \"name\": \"a\", \"event\": \"failed\" }\n\
                   { \"type\": \"suite\", \"event\": \"failed\" }\n"
        .into();
    let r = join("cassini-tracing", &[lib, file], &[]);
    let of = |t: &Target| {
        r.tests
            .iter()
            .filter(|x| &x.target == t)
            .map(|x| x.outcome)
            .collect::<Vec<_>>()
    };
    assert_eq!(of(&Target::Lib), vec![Outcome::Passed]);
    assert_eq!(of(&Target::Test("lib".into())), vec![Outcome::Failed]);
    let text = judge(&[r]).to_string();
    assert!(
        text.contains("  cassini-tracing --test lib a: failed\n"),
        "{text}"
    );
}

#[test]
fn a_target_is_written_and_read_as_cargo_selects_it() {
    for (t, s) in [
        (Target::Lib, "--lib"),
        (Target::Bin("polar-sign".into()), "--bin polar-sign"),
        (Target::Test("graph_write".into()), "--test graph_write"),
    ] {
        assert_eq!(t.to_string(), s);
        assert_eq!(s.parse::<Target>(), Ok(t));
    }
    for bad in ["lib", "--test", "--test ", "--bench x", "--bin a b"] {
        assert!(bad.parse::<Target>().is_err(), "{bad}");
    }
}

/// A crate's `tests.dhall` beside the workspace's type, as the repository has them: `crate/tests.dhall` importing
/// `../test-needs.dhall`.
fn declared_in(text: &str) -> anyhow::Result<Declared> {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("test-needs.dhall"),
        include_str!("../../test-needs.dhall"),
    )
    .unwrap();
    std::fs::create_dir(dir.path().join("crate")).unwrap();
    let file = dir.path().join("crate/tests.dhall");
    std::fs::write(&file, text).unwrap();
    declarations(&file)
}

#[test]
fn a_crates_declarations_are_read_from_its_tests_dhall_in_the_workspaces_type() {
    let read = declared_in(
        r#"let T = ../test-needs.dhall
           in  T::{ needs =
                  [ T.needs.service "neo4j" (T.Target.Test "graph_write") T.whole
                  , T.needs.machine "gpu" T.Target.Lib [ "gpu::kernels", "gpu::open" ]
                  , T.needs.machine "nix" (T.Target.Bin "polar-store") T.whole
                  ]
                }"#,
    )
    .unwrap()
    .needs;
    assert_eq!(
        read,
        vec![
            Declaration {
                need: Need::Service("neo4j".into()),
                target: Target::Test("graph_write".into()),
                within: vec![],
            },
            Declaration {
                need: Need::Machine("gpu".into()),
                target: Target::Lib,
                within: vec!["gpu::kernels".into(), "gpu::open".into()],
            },
            Declaration {
                need: Need::Machine("nix".into()),
                target: Target::Bin("polar-store".into()),
                within: vec![],
            },
        ]
    );
    // None at all is the type's default, of needs and of reads.
    assert_eq!(
        declared_in("let T = ../test-needs.dhall in T::{=}").unwrap(),
        Declared::default()
    );
}

#[test]
fn a_tests_dhall_not_of_the_type_or_naming_nothing_is_refused() {
    for bad in [
        // Not the type: a target that is no union of it.
        r#"let T = ../test-needs.dhall in T::{ needs = [ { need = T.Need.Service "neo4j", target = "lib", within = T.whole } ] }"#,
        // An empty name, and one with a space: each is matched exactly.
        r#"let T = ../test-needs.dhall in T::{ needs = [ T.needs.service "" T.Target.Lib T.whole ] }"#,
        r#"let T = ../test-needs.dhall in T::{ needs = [ T.needs.machine "a gpu" T.Target.Lib T.whole ] }"#,
        r#"let T = ../test-needs.dhall in T::{ needs = [ T.needs.machine "gpu" T.Target.Lib [ "gpu:: kernels" ] ] }"#,
        r#"let T = ../test-needs.dhall in T::{ needs = [ T.needs.machine "gpu" (T.Target.Test "") T.whole ] }"#,
        // A read of no path, from the filesystem's root, with a space, or with an empty part: a read is a directory
        // named from the workspace's root, exactly.
        r#"let T = ../test-needs.dhall in T::{ reads = [ T.read T.Target.Lib [ "" ] ] }"#,
        r#"let T = ../test-needs.dhall in T::{ reads = [ T.read T.Target.Lib [ "/etc" ] ] }"#,
        r#"let T = ../test-needs.dhall in T::{ reads = [ T.read T.Target.Lib [ "a b" ] ] }"#,
        r#"let T = ../test-needs.dhall in T::{ reads = [ T.read T.Target.Lib [ "a//b" ] ] }"#,
        r#"let T = ../test-needs.dhall in T::{ reads = [ T.read T.Target.Lib [ "a/" ] ] }"#,
        r#"let T = ../test-needs.dhall in T::{ reads = [ T.read (T.Target.Bin "") [ "a" ] ] }"#,
        // A read naming no directory at all.
        r#"let T = ../test-needs.dhall in T::{ reads = [ T.read T.Target.Lib ([] : List Text) ] }"#,
        // Not Dhall.
        "needs:",
    ] {
        assert!(declared_in(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_crates_reads_are_read_from_its_tests_dhall_beside_its_needs() {
    let read = declared_in(
        r#"let T = ../test-needs.dhall
           in  T::{ needs = [ T.needs.service "neo4j" T.Target.Lib T.whole ]
                  , reads =
                    [ T.read T.Target.Lib [ "polar-projection/examples" ]
                    , T.read (T.Target.Test "every_binary") [ ".", "../../infra/seeds" ]
                    ]
                  }"#,
    )
    .unwrap();
    assert_eq!(read.needs.len(), 1);
    assert_eq!(
        read.reads,
        vec![
            Read {
                target: Target::Lib,
                paths: vec!["polar-projection/examples".into()],
            },
            Read {
                target: Target::Test("every_binary".into()),
                paths: vec![".".into(), "../../infra/seeds".into()],
            },
        ]
    );
    // Reads alone, needing nothing.
    let alone = declared_in(
        r#"let T = ../test-needs.dhall in T::{ reads = [ T.read (T.Target.Test "reader") [ "report/fuzz/seeds" ] ] }"#,
    )
    .unwrap();
    assert!(alone.needs.is_empty());
    assert_eq!(alone.reads.len(), 1);
}

#[test]
fn a_read_for_a_binary_the_package_has_not_is_stale() {
    let run = passing("--lib", &["a"]);
    let read = |target: &str| Read {
        target: target.parse().unwrap(),
        paths: vec!["polar-projection/examples".into()],
    };
    let mut r = join("p", std::slice::from_ref(&run), &[]);
    // Its own binary's read names a run: nothing stale.
    assert!(unread(std::slice::from_ref(&run), &[read("--lib")]).is_empty());
    r.stale_reads = unread(
        std::slice::from_ref(&run),
        &[read("--lib"), read("--test gone")],
    );
    assert_eq!(r.stale_reads, vec![read("--test gone")]);
    assert!(r.fails());
    let j = judge(&[r]);
    assert!(j.fails());
    assert_eq!(j.totals.stale, 1);
    let text = j.to_string();
    assert!(
        text.contains(
            "  p: declared to read polar-projection/examples for --test gone, which is no test binary of the package\n"
        ),
        "{text}"
    );
}

#[test]
fn a_package_s_reads_are_judged_from_what_the_build_gives() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("events.jsonl"), ABORTED).unwrap();
    std::fs::write(dir.path().join("list"), LIST).unwrap();
    std::fs::write(dir.path().join("status"), "134\n").unwrap();
    let input: Input = serde_json::from_value(serde_json::json!({
        "package": "p",
        "runs": [{ "target": "lib", "harness": "libtest", "out": dir.path() }],
        "declared": [],
        "reads": [{ "target": { "test": "gone" }, "paths": ["."] }],
    }))
    .unwrap();
    let r = tested(&input).unwrap();
    assert_eq!(r.stale_reads.len(), 1);
    // A build that gives no reads, as before there were any, reads as none.
    let input: Input = serde_json::from_value(serde_json::json!({
        "package": "p",
        "runs": [{ "target": "lib", "harness": "libtest", "out": dir.path() }],
    }))
    .unwrap();
    assert!(tested(&input).unwrap().stale_reads.is_empty());
}
