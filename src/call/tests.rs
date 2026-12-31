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

fn args(s: &[&str]) -> Vec<String> {
    s.iter().map(|a| a.to_string()).collect()
}

fn compile(s: &[&str]) -> Compile {
    match read(&args(s)) {
        Ok(Call::Compile(c)) => c,
        other => panic!("not a compile: {other:?}"),
    }
}

// A library for the target, as Cargo called rustc for serde_core in kube-observer's recording.
const LIBRARY: &[&str] = &[
    "--crate-name",
    "serde_core",
    "--edition=2021",
    "/build/vendor/r/serde_core-1.0.229/src/lib.rs",
    "--error-format=json",
    "--json=diagnostic-rendered-ansi,artifacts,future-incompat,unused-externs-silent",
    "--crate-type",
    "lib",
    "--emit=dep-info,metadata,link",
    "-Z",
    "embed-metadata=no",
    "-C",
    "opt-level=3",
    "-C",
    "metadata=2c43cb7534652353",
    "-C",
    "extra-filename=-4cb6cea260b0ebd8",
    "--out-dir",
    "/build/source/target/x86_64-unknown-linux-musl/release/build/serde_core/4cb6cea260b0ebd8/out",
    "--target",
    "x86_64-unknown-linux-musl",
];

// A build script, compiled for the build machine: no target, and no suffix to its file's name.
const BUILD_SCRIPT: &[&str] = &[
    "--crate-name",
    "build_script_build",
    "--edition=2021",
    "/build/vendor/r/proc-macro2-1.0.107/build.rs",
    "--error-format=json",
    "--json=diagnostic-rendered-ansi,artifacts,future-incompat,unused-externs-silent",
    "--crate-type",
    "bin",
    "--emit=dep-info,link",
    "-C",
    "metadata=8ffbc0ebb0532eb3",
    "--out-dir",
    "/build/source/target/release/build/proc-macro2/3ba8362cd8c8f685/out",
];

#[test]
fn a_library_is_read_as_cargo_called_it() {
    let c = compile(LIBRARY);
    assert_eq!(c.crate_name, "serde_core");
    assert_eq!(c.extra_filename, "-4cb6cea260b0ebd8");
    assert_eq!(c.emits, vec![Emit::DepInfo, Emit::Metadata, Emit::Link]);
    assert_eq!(c.crate_types, vec![CrateType::Lib]);
    assert_eq!(c.target.as_deref(), Some("x86_64-unknown-linux-musl"));
    assert!(c.artifact_messages);
    assert!(!c.for_the_build_machine());
    let files: Vec<_> = c.outputs().into_iter().map(|o| o.file).collect();
    assert_eq!(
        files,
        [
            "serde_core-4cb6cea260b0ebd8.d",
            "libserde_core-4cb6cea260b0ebd8.rmeta",
            "libserde_core-4cb6cea260b0ebd8.rlib"
        ]
    );
}

#[test]
fn a_build_script_is_for_the_build_machine_and_its_file_has_no_suffix() {
    let c = compile(BUILD_SCRIPT);
    assert!(c.is_build_script());
    assert!(c.for_the_build_machine());
    assert_eq!(c.extra_filename, "");
    let files: Vec<_> = c.outputs().into_iter().map(|o| o.file).collect();
    assert_eq!(files, ["build_script_build.d", "build_script_build"]);
}

#[test]
fn a_build_script_in_a_file_of_its_own_is_one_too() {
    // openssl-sys's build script is build/main.rs; Cargo names its crate for the file's stem.
    let c = compile(&[
        "--crate-name",
        "build_script_main",
        "/v/openssl-sys/build/main.rs",
        "--crate-type",
        "bin",
        "--emit=dep-info,link",
        "--out-dir",
        "/t/release/build/openssl-sys/h/out",
    ]);
    assert!(c.is_build_script());
    assert!(
        !compile(&[
            "--crate-name",
            "app",
            "--crate-type",
            "bin",
            "--out-dir",
            "/o"
        ])
        .is_build_script()
    );
}

#[test]
fn a_proc_macro_is_a_shared_object() {
    let c = compile(&[
        "--crate-name",
        "serde_derive",
        "--crate-type",
        "proc-macro",
        "--emit=dep-info,link",
        "-C",
        "extra-filename=-ab",
        "--out-dir",
        "/o",
    ]);
    assert_eq!(
        c.outputs().into_iter().map(|o| o.file).collect::<Vec<_>>(),
        ["serde_derive-ab.d", "libserde_derive-ab.so"]
    );
}

#[test]
fn queries_are_not_compiles() {
    for q in [
        &["-vV"][..],
        &[
            "-",
            "--crate-name",
            "___",
            "--print=file-names",
            "--crate-type",
            "bin",
        ][..],
        &["--crate-name", "x", "--print", "cfg", "--out-dir", "/o"][..],
    ] {
        assert_eq!(read(&args(q)), Ok(Call::Query), "{q:?}");
    }
}

#[test]
fn every_spelling_rustc_takes_is_read_and_the_last_value_wins() {
    let c = compile(&[
        "--crate-name=a",
        "--crate-type=bin,lib",
        "--crate-type",
        "rlib",
        "-Cextra-filename=-1",
        "-C",
        "extra-filename=-2",
        "--out-dir=/o",
        "--emit",
        "link",
        "--target=t",
    ]);
    assert_eq!(c.crate_name, "a");
    assert_eq!(
        c.crate_types,
        vec![CrateType::Bin, CrateType::Lib, CrateType::Rlib]
    );
    assert_eq!(c.extra_filename, "-2");
    assert_eq!(c.out_dir, "/o");
    assert_eq!(c.target.as_deref(), Some("t"));
    assert!(!c.artifact_messages);
}

#[test]
fn a_call_is_never_read_half_understood() {
    assert_eq!(
        read(&args(&["--crate-name"])),
        Err(NotACall::NoValue("--crate-name".into()))
    );
    assert_eq!(
        read(&args(&["--crate-name", "a"])),
        Err(NotACall::NoOutDir("a".into()))
    );
    assert_eq!(
        read(&args(&[
            "--crate-name",
            "a",
            "--out-dir",
            "/o",
            "--emit=llvm-ir"
        ])),
        Err(NotACall::UnknownEmit("llvm-ir".into()))
    );
    assert_eq!(
        read(&args(&[
            "--crate-name",
            "a",
            "--out-dir",
            "/o",
            "--crate-type",
            "wasm"
        ])),
        Err(NotACall::UnknownCrateType("wasm".into()))
    );
    assert_eq!(
        read(&args(&["--crate-name", "a", "--out-dir"])),
        Err(NotACall::NoValue("--out-dir".into()))
    );
    assert_eq!(
        read(&args(&["--crate-name", "a", "--out-dir", "/o", "-C"])),
        Err(NotACall::NoValue("-C".into()))
    );
}

#[test]
fn an_emit_with_a_path_is_read_as_its_kind() {
    let c = compile(&[
        "--crate-name",
        "a",
        "--out-dir",
        "/o",
        "--emit=dep-info=/x/a.d,link",
    ]);
    assert_eq!(c.emits, vec![Emit::DepInfo, Emit::Link]);
}

/// A test is compiled into a test harness, an executable, with `--test` and no `--crate-type`: it is read as a test,
/// whatever kind its target is, never as the library rustc's default would make it.
#[test]
fn a_test_is_read_as_a_test() {
    let c = compile(&[
        "--crate-name",
        "kube_observer",
        "--edition=2024",
        "kubernetes/observe/src/main.rs",
        "--emit=dep-info,metadata",
        "--test",
        "--out-dir",
        "/w/target/t/release/build/kube-observer/x/out",
    ]);
    assert_eq!(c.crate_types, vec![CrateType::Test]);
}

/// A crate given neither `--crate-type` nor `--test` is compiled as rustc's default makes it, an executable: as Cargo
/// compiles a test whose harness is its own (`harness = false`).
#[test]
fn a_crate_with_no_type_given_is_an_executable_as_rustc_makes_it() {
    let c = compile(&[
        "--crate-name",
        "worker",
        "--edition=2024",
        "polar-agent-builder/tests/worker.rs",
        "--emit=dep-info,metadata",
        "--out-dir",
        "/w/target/t/release/build/polar-agent-builder/x/out",
    ]);
    assert_eq!(c.crate_types, vec![CrateType::Bin]);
}
