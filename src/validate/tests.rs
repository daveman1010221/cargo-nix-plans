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
use crate::plan::plan;
use crate::record::Line;

fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn compile(args: &[&str], name: &str, extra: &[(&str, &str)]) -> Line {
    let mut e = env(&[
        ("CARGO_MANIFEST_DIR", &format!("/w/{name}")),
        ("CARGO_PKG_NAME", name),
        ("CARGO_PKG_VERSION", "0.1.0"),
    ]);
    e.extend(env(extra));
    Line::Compile {
        args: args.iter().map(|a| a.to_string()).collect(),
        cwd: "/w".into(),
        env: e,
        compiled: false,
        manifest_dir_real: format!("/w/{name}"),
    }
}

/// dep's build script, compiled and run; dep for the target with feature `extra`; app linking it.
fn recording() -> Vec<Line> {
    vec![
        compile(
            &[
                "--crate-name",
                "build_script_build",
                "--crate-type",
                "bin",
                "--cfg",
                "feature=\"extra\"",
                "--out-dir",
                "/w/target/release/build/dep/s/out",
            ],
            "dep",
            &[],
        ),
        Line::Run {
            script: "/w/target/release/build/dep/s/out/build_script_build.real".into(),
            args: vec![],
            cwd: "/w/dep".into(),
            env: env(&[
                ("CARGO_MANIFEST_DIR", "/w/dep"),
                ("CARGO_PKG_NAME", "dep"),
                ("CARGO_PKG_VERSION", "0.1.0"),
                ("OUT_DIR", "/w/target/t/release/build/dep/r/out"),
            ]),
            stdout: String::new(),
            status: 0,
            manifest_dir_real: "/w/dep".into(),
        },
        compile(
            &[
                "--crate-name",
                "dep",
                "--crate-type",
                "lib",
                "--emit=metadata,link",
                "-C",
                "extra-filename=-d",
                "--cfg",
                "feature=\"extra\"",
                "--out-dir",
                "/w/target/t/release/build/dep/d/out",
                "--target",
                "t",
            ],
            "dep",
            &[("OUT_DIR", "/w/target/t/release/build/dep/r/out")],
        ),
        compile(
            &[
                "--crate-name",
                "app",
                "--crate-type",
                "bin",
                "--out-dir",
                "/w/target/t/release/build/app/a/out",
                "--target",
                "t",
                "--extern",
                "dep=/w/target/t/release/build/dep/d/out/libdep-d.rlib",
            ],
            "app",
            &[],
        ),
    ]
}

/// The same build as Cargo's unit graph says it.
fn graph(dep_features: &[&str]) -> UnitGraph {
    let f: Vec<String> = dep_features.iter().map(|s| s.to_string()).collect();
    serde_json::from_value(serde_json::json!({
        "version": 1,
        "units": [
            { "pkg_id": "path+file:///w/dep#0.1.0", "target": { "kind": ["custom-build"], "crate_types": ["bin"], "name": "build-script-build" },
              "platform": null, "mode": "build", "features": f, "dependencies": [] },
            { "pkg_id": "path+file:///w/dep#0.1.0", "target": { "kind": ["custom-build"], "crate_types": ["bin"], "name": "build-script-build" },
              "platform": null, "mode": "run-custom-build", "features": f, "dependencies": [ { "index": 0 } ] },
            { "pkg_id": "path+file:///w/dep#0.1.0", "target": { "kind": ["lib"], "crate_types": ["lib"], "name": "dep" },
              "platform": "t", "mode": "build", "features": f, "dependencies": [ { "index": 1 } ] },
            { "pkg_id": "path+file:///w/app#0.1.0", "target": { "kind": ["bin"], "crate_types": ["bin"], "name": "app" },
              "platform": "t", "mode": "build", "features": [], "dependencies": [ { "index": 2 } ] },
        ],
    }))
    .unwrap()
}

#[test]
fn a_plan_of_the_build_cargo_would_make_agrees_with_its_unit_graph() {
    let p = plan("/w", "/w/target", &recording()).unwrap();
    let d = validate(&p, &graph(&["extra"]));
    assert!(d.is_empty(), "{d:?}");
}

#[test]
fn a_feature_cargo_now_plans_and_the_plan_lacks_is_named() {
    let p = plan("/w", "/w/target", &recording()).unwrap();
    let d = validate(&p, &graph(&["extra", "more"]));
    assert!(!d.is_empty());
    assert!(d.only_cargo.iter().any(|x| x.contains("\"more\"")), "{d:?}");
    assert!(d.only_plan.iter().all(|x| !x.contains("\"more\"")), "{d:?}");
}

#[test]
fn a_crate_the_plan_has_and_cargo_no_longer_plans_is_named() {
    let p = plan("/w", "/w/target", &recording()).unwrap();
    let mut g = graph(&["extra"]);
    g.units.pop();
    let d = validate(&p, &g);
    assert!(d.only_plan.iter().any(|x| x.contains("\"app\"")), "{d:?}");
}

#[test]
fn a_package_is_named_by_its_id_either_way() {
    assert_eq!(
        package_of("registry+https://github.com/rust-lang/crates.io-index#ahash@0.8.12"),
        "ahash@0.8.12"
    );
    assert_eq!(package_of("path+file:///w/dep#0.1.0"), "dep@0.1.0");
    assert_eq!(
        package_of("path+file:///w/kubernetes/observe#kube-observer@1.0.0"),
        "kube-observer@1.0.0"
    );
    assert_eq!(
        package_of("git+https://github.com/x/gitoxide?rev=3#gix@0.90.0"),
        "gix@0.90.0"
    );
    // A git package whose name is its repository's: Cargo leaves the name out, and the URL keeps its query.
    assert_eq!(
        package_of("git+https://github.com/rust-random/getrandom?tag=v0.3.3#0.3.3"),
        "getrandom@0.3.3"
    );
}

#[test]
fn a_build_script_in_a_file_of_its_own_is_named_as_cargo_names_its_crate() {
    // openssl-sys's build script is build/main.rs: its target is build-script-main, its crate build_script_main.
    let t = GraphTarget {
        kind: vec!["custom-build".into()],
        crate_types: vec!["bin".into()],
        name: "build-script-main".into(),
    };
    assert_eq!(crate_name_of(&t), "build_script_main");
}

/// A check plan holds tests (analysis-per-plan.md): Cargo's unit graph of a check names a test by its target's kind (a
/// library's tests `lib`, a binary's or an integration test's `bin`), in the mode `check` as any check, and the plan
/// names it a test; the two agree, whatever its target's kind.
#[test]
fn a_test_in_the_plan_is_the_test_cargo_plans_whatever_its_target_s_kind() {
    let mut lines = recording();
    lines.push(compile(
        &[
            "--crate-name",
            "app",
            "--test",
            "--out-dir",
            "/w/target/t/release/build/app/t/out",
            "--target",
            "t",
            "--extern",
            "dep=/w/target/t/release/build/dep/d/out/libdep-d.rmeta",
        ],
        "app",
        &[],
    ));
    let p = plan("/w", "/w/target", &lines).unwrap();
    let mut g = graph(&["extra"]);
    let test = g.units[3].clone();
    g.units.push(test);
    let d = validate(&p, &g);
    assert!(d.is_empty(), "{d:?}");
    // And a test Cargo does not plan is still named, as any unit is.
    let mut fewer = graph(&["extra"]);
    fewer.units.truncate(4);
    let d = validate(&p, &fewer);
    assert!(d.only_plan.iter().any(|x| x.contains("\"test\"")), "{d:?}");
}

/// A test plan (`cargo test --no-run`, docs/plans/build-tests.md): Cargo's unit graph names every test target in the mode
/// `test`, and a test with a main of its own (`harness = false`) is compiled as a program, without `--test`, Cargo giving
/// it CARGO_TARGET_TMPDIR as it gives every integration test. The plan names it a test, so the two agree, in a test plan
/// as in a check plan, where Cargo names it a program.
#[test]
fn a_test_with_its_own_harness_is_the_test_cargo_plans() {
    let worker = |mode: &str| {
        let mut lines = recording();
        lines.push(compile(
            &[
                "--crate-name",
                "worker",
                "--crate-type",
                "bin",
                "--out-dir",
                "/w/target/t/release/build/app/w/out",
                "--target",
                "t",
                "--extern",
                "dep=/w/target/t/release/build/dep/d/out/libdep-d.rlib",
            ],
            "app",
            &[("CARGO_TARGET_TMPDIR", "/w/target/tmp")],
        ));
        let p = plan("/w", "/w/target", &lines).unwrap();
        let mut g = graph(&["extra"]);
        let mut test = g.units[3].clone();
        test.mode = mode.into();
        test.target.kind = vec!["test".into()];
        test.target.name = "worker".into();
        g.units.push(test);
        validate(&p, &g)
    };
    let d = worker("test");
    assert!(d.is_empty(), "{d:?}");
    let d = worker("check");
    assert!(d.is_empty(), "{d:?}");
}

/// A test plan whose integration test runs its package's program (`CARGO_BIN_EXE_app`) agrees with Cargo's unit graph,
/// which names the program among the test's dependencies (a build, 2026-12-20: twelve test plans differed by
/// exactly that; polar-build-plan's own, checked locally, did not show it, its program having its library's crate name).
#[test]
fn an_integration_test_that_runs_its_program_is_the_test_cargo_plans() {
    let mut lines = recording();
    // The program, as Cargo names it to its compile.
    if let Line::Compile { env, .. } = &mut lines[3] {
        env.insert("CARGO_BIN_NAME".into(), "app".into());
    }
    lines.push(compile(
        &[
            "--crate-name",
            "end_to_end",
            "--test",
            "--out-dir",
            "/w/target/t/release/build/app/e/out",
            "--target",
            "t",
            "--extern",
            "dep=/w/target/t/release/build/dep/d/out/libdep-d.rlib",
        ],
        "app",
        &[
            ("CARGO_TARGET_TMPDIR", "/w/target/tmp"),
            ("CARGO_BIN_EXE_app", "/w/target/t/release/app"),
        ],
    ));
    let p = plan("/w", "/w/target", &lines).unwrap();
    let mut g = graph(&["extra"]);
    let mut test = g.units[3].clone();
    test.mode = "test".into();
    test.target.kind = vec!["test".into()];
    test.target.name = "end_to_end".into();
    test.dependencies.push(GraphDep { index: 3 });
    g.units.push(test);
    let d = validate(&p, &g);
    assert!(d.is_empty(), "{d:?}");
}
