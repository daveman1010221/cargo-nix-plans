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
use crate::record::Line;

const T: &str = "/w/target";

fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn compile(args: &[&str], manifest: &str, extra_env: &[(&str, &str)]) -> Line {
    let mut e = env(&[
        ("CARGO_MANIFEST_DIR", manifest),
        ("CARGO_MAKEFLAGS", "-j --jobserver-auth=3,4"),
        ("NUM_JOBS", "6"),
    ]);
    e.extend(env(extra_env));
    Line::Compile {
        args: args.iter().map(|a| a.to_string()).collect(),
        cwd: "/w".into(),
        env: e,
        compiled: false,
        manifest_dir_real: manifest.into(),
    }
}

/// The toy workspace's recording: dep's build script, compiled and run, dep for the target, and app linking it.
pub(crate) fn toy() -> Vec<Line> {
    vec![
        compile(
            &[
                "--crate-name",
                "build_script_build",
                "/w/dep/build.rs",
                "--crate-type",
                "bin",
                "--emit=dep-info,link",
                "--out-dir",
                "/w/target/release/build/dep/s1/out",
            ],
            "/w/dep",
            &[],
        ),
        Line::Run {
            script: "/w/target/release/build/dep/s1/out/build_script_build.real".into(),
            args: vec![],
            cwd: "/w/dep".into(),
            env: env(&[
                ("CARGO_MANIFEST_DIR", "/w/dep"),
                ("OUT_DIR", "/w/target/t/release/build/dep/r1/out"),
                ("NUM_JOBS", "6"),
            ]),
            stdout: "cargo:rustc-cfg=from_script\n".into(),
            status: 0,
            manifest_dir_real: "/w/dep".into(),
        },
        compile(
            &[
                "--crate-name",
                "dep",
                "/w/dep/src/lib.rs",
                "--crate-type",
                "lib",
                "--emit=dep-info,metadata,link",
                "-C",
                "extra-filename=-d1",
                "--out-dir",
                "/w/target/t/release/build/dep/d1/out",
                "--target",
                "t",
                "--cfg",
                "from_script",
            ],
            "/w/dep",
            &[("OUT_DIR", "/w/target/t/release/build/dep/r1/out")],
        ),
        compile(
            &[
                "--crate-name",
                "app",
                "/w/app/src/main.rs",
                "--crate-type",
                "bin",
                "--emit=dep-info,link",
                "--out-dir",
                "/w/target/t/release/build/app/a1/out",
                "--target",
                "t",
                "--extern",
                "dep=/w/target/t/release/build/dep/d1/out/libdep-d1.rlib",
                "--extern",
                "dep=/w/target/t/release/build/dep/d1/out/libdep-d1.rmeta",
            ],
            "/w/app",
            &[],
        ),
    ]
}

#[test]
fn the_toy_recording_makes_its_plan() {
    let p = plan("/w", T, &toy()).unwrap();
    assert_eq!(p.version, VERSION);
    let keys: Vec<_> = p.units.iter().map(|u| u.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "release/build/dep/s1/out/build_script_build",
            "t/release/build/app/a1/out/app",
            "t/release/build/dep/d1/out/dep-d1"
        ]
    );
    let app = &p.units[1];
    assert_eq!(
        app.deps,
        vec![
            Dep {
                unit: "t/release/build/dep/d1/out/dep-d1".into(),
                needs: Needs::Metadata
            },
            Dep {
                unit: "t/release/build/dep/d1/out/dep-d1".into(),
                needs: Needs::Code
            },
        ]
    );
    assert!(p.units[0].for_build_machine && !app.for_build_machine);
    assert_eq!(p.runs.len(), 1);
    assert_eq!(p.runs[0].key, "run:t/release/build/dep/r1/out");
    assert_eq!(
        p.runs[0].script,
        "release/build/dep/s1/out/build_script_build"
    );
    assert_eq!(p.runs[0].out_dir, "/w/target/t/release/build/dep/r1/out");
}

#[test]
fn cargo_s_plumbing_is_not_in_the_plan() {
    let p = plan("/w", T, &toy()).unwrap();
    for e in p
        .units
        .iter()
        .map(|u| &u.env)
        .chain(p.runs.iter().map(|r| &r.env))
    {
        assert!(
            !e.contains_key("CARGO_MAKEFLAGS") && !e.contains_key("NUM_JOBS"),
            "{e:?}"
        );
        assert!(e.contains_key("CARGO_MANIFEST_DIR"));
    }
}

#[test]
fn a_call_is_given_the_runs_whose_output_it_names() {
    let p = plan("/w", T, &toy()).unwrap();
    let dep = &p.units[2];
    assert_eq!(dep.crate_name, "dep");
    assert_eq!(
        dep.runs,
        ["run:t/release/build/dep/r1/out"],
        "its OUT_DIR is its script's run"
    );
    assert!(p.units[0].runs.is_empty() && p.units[1].runs.is_empty());
    assert!(p.runs[0].runs.is_empty(), "a run is not given itself");
}

#[test]
fn a_plan_names_no_store_path_of_its_crates() {
    let mut lines = toy();
    if let Line::Compile {
        manifest_dir_real, ..
    } = &mut lines[2]
    {
        *manifest_dir_real = "/nix/store/abc-dep-1.0".into();
    }
    let text = serde_json::to_string(&plan("/w", T, &lines).unwrap()).unwrap();
    assert!(
        !text.contains("/nix/store/abc-dep-1.0"),
        "a vendored crate is found by name and version, not its path"
    );
}

#[test]
fn a_dependency_nothing_made_is_refused() {
    let mut lines = toy();
    lines.remove(2);
    assert!(matches!(
        plan("/w", T, &lines),
        Err(NotAPlan::UnknownDependency { .. })
    ));
}

#[test]
fn a_run_of_a_script_nothing_compiled_is_refused() {
    let mut lines = toy();
    lines.remove(0);
    assert!(matches!(
        plan("/w", T, &lines),
        Err(NotAPlan::UnknownScript(_))
    ));
}

#[test]
fn an_output_outside_the_target_directory_is_refused() {
    let lines = vec![compile(
        &["--crate-name", "x", "--out-dir", "/elsewhere"],
        "/w/x",
        &[],
    )];
    assert!(matches!(
        plan("/w", T, &lines),
        Err(NotAPlan::OutsideTarget(..))
    ));
}

/// A test with a main of its own (`harness = false`, docs/plans/build-tests.md) is compiled as a program, without
/// `--test`; Cargo gives it CARGO_TARGET_TMPDIR, as it gives every integration test and bench, and plans it as a test.
/// The plan names it a test, so it is run as one and agrees with Cargo's unit graph; a program, given no such variable,
/// stays a program.
#[test]
fn a_test_with_its_own_harness_is_a_test() {
    let worker = |extra: &[(&str, &str)]| {
        let lines = vec![compile(
            &[
                "--crate-name",
                "worker",
                "--crate-type",
                "bin",
                "--emit=link",
                "--out-dir",
                "/w/target/t/release/build/app/w/out",
                "--target",
                "t",
            ],
            "/w/app",
            extra,
        )];
        plan("/w", T, &lines).unwrap().units[0].clone()
    };
    let test = worker(&[("CARGO_TARGET_TMPDIR", "/w/target/tmp")]);
    assert_eq!(test.crate_types, ["test"]);
    assert_eq!(test.outputs, ["worker"]);
    assert_eq!(worker(&[]).crate_types, ["bin"]);
}

/// An integration test that runs its package's programs (`env!("CARGO_BIN_EXE_<name>")`) is given them: Cargo builds
/// each before the test and its unit graph names them among the test's dependencies, though no `--extern` does (a
/// build, 2026-12-20: twelve packages' test plans differed from Cargo's by exactly their programs). The plan
/// names each, by the program Cargo names `CARGO_BIN_NAME`, as its code; the program's own test harness, which Cargo
/// names alike, is not it. A check builds no program, though Cargo names the test its programs all the same, and its
/// unit graph gives the test none (a build, 2026-12-20: the same twelve packages' check plans differed by
/// them): a program only checked is not given.
#[test]
fn an_integration_test_depends_on_the_programs_it_runs() {
    let out = |d: &str| format!("/w/target/t/release/build/app/{d}/out");
    let (bin, harness, it) = (out("b"), out("h"), out("i"));
    let planned = |emit: &str| {
        let lines = vec![
            compile(
                &[
                    "--crate-name",
                    "app_server",
                    "--crate-type",
                    "bin",
                    emit,
                    "--out-dir",
                    &bin,
                    "--target",
                    "t",
                ],
                "/w/app",
                &[("CARGO_BIN_NAME", "app-server")],
            ),
            compile(
                &[
                    "--crate-name",
                    "app_server",
                    "--test",
                    emit,
                    "--out-dir",
                    &harness,
                    "--target",
                    "t",
                ],
                "/w/app",
                &[("CARGO_BIN_NAME", "app-server")],
            ),
            compile(
                &[
                    "--crate-name",
                    "end_to_end",
                    "--test",
                    emit,
                    "--out-dir",
                    &it,
                    "--target",
                    "t",
                ],
                "/w/app",
                &[
                    ("CARGO_TARGET_TMPDIR", "/w/target/tmp"),
                    ("CARGO_BIN_EXE_app-server", "/w/target/t/release/app-server"),
                ],
            ),
            // Another package's program of the same name is not this test's.
            compile(
                &[
                    "--crate-name",
                    "app_server",
                    "--crate-type",
                    "bin",
                    emit,
                    "--out-dir",
                    &out("o"),
                    "--target",
                    "t",
                ],
                "/w/other",
                &[("CARGO_BIN_NAME", "app-server")],
            ),
        ];
        plan("/w", T, &lines).unwrap()
    };
    let built = planned("--emit=dep-info,link");
    let unit = |p: &Plan, dir: &str| p.units.iter().find(|u| u.out_dir == dir).unwrap().clone();
    assert_eq!(
        unit(&built, &it).deps,
        [Dep {
            unit: unit(&built, &bin).key,
            needs: Needs::Code
        }]
    );
    assert!(unit(&built, &harness).deps.is_empty());
    let checked = planned("--emit=dep-info,metadata");
    assert!(unit(&checked, &it).deps.is_empty());
}
