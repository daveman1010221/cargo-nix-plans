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

//! Recording a real Cargo build (docs/plans/build-what-changed/crate-derivations.md, question 4): a small workspace with
//! a build script, a proc macro, a library compiled against another's metadata, and a program, recorded with stand-ins
//! for every compile not for the build machine and again with every crate compiled, gives the same plan; and the build
//! script's run is recorded with what it printed.

use cargo_nix_plans::plan::{Needs, Plan};
use std::fs;
use std::path::Path;
use std::process::Command;

fn write(root: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let p = root.join(path);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }
}

fn toy(root: &Path) {
    write(
        root,
        &[
            (
                "Cargo.toml",
                "[workspace]\nmembers = [\"dep\", \"mid\", \"mac\", \"app\"]\nresolver = \"2\"\n",
            ),
            (
                "dep/Cargo.toml",
                "[package]\nname = \"dep\"\nversion = \"0.1.0\"\nedition = \"2024\"\nlinks = \"depthing\"\n[features]\nextra = []\n",
            ),
            (
                "dep/build.rs",
                r#"fn main() {
    println!("cargo:rustc-cfg=from_script");
    println!("cargo:rustc-check-cfg=cfg(from_script)");
    println!("cargo:rustc-env=DEP_STAMP={}", std::env::var("TARGET").unwrap());
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out.join("gen.rs"), "pub const GEN: u32 = 7;").unwrap();
}
"#,
            ),
            (
                "dep/src/lib.rs",
                "include!(concat!(env!(\"OUT_DIR\"), \"/gen.rs\"));\n#[cfg(from_script)]\npub fn stamp() -> &'static str { env!(\"DEP_STAMP\") }\npub fn generic<T: Into<u64>>(x: T) -> u64 { x.into() + GEN as u64 }\n",
            ),
            (
                "mac/Cargo.toml",
                "[package]\nname = \"mac\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n",
            ),
            (
                "mac/src/lib.rs",
                "use proc_macro::TokenStream;\n#[proc_macro]\npub fn answer(_: TokenStream) -> TokenStream { \"42u64\".parse().unwrap() }\n",
            ),
            (
                "mid/Cargo.toml",
                "[package]\nname = \"mid\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\ndep = { path = \"../dep\" }\nmac = { path = \"../mac\" }\n",
            ),
            (
                "mid/src/lib.rs",
                "pub fn twice<T: Into<u64> + Copy>(x: T) -> u64 { dep::generic(x) * 2 + mac::answer!() }\n",
            ),
            (
                "app/Cargo.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\ndep = { path = \"../dep\", features = [\"extra\"] }\nmid = { path = \"../mid\" }\n",
            ),
            (
                "app/src/main.rs",
                "fn main() { println!(\"{} {} {}\", dep::stamp(), dep::generic(3u8), mid::twice(5u16)); }\n",
            ),
        ],
    );
}

fn host() -> String {
    let out = Command::new("rustc")
        .arg("-vV")
        .output()
        .expect("rustc on PATH");
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix("host: ").map(str::to_string))
        .unwrap()
}

fn record(root: &Path, plan: &Path, compile_all: bool) -> Plan {
    let target = root.join("target");
    let _ = fs::remove_dir_all(&target);
    let mut c = Command::new(env!("CARGO_BIN_EXE_cargo-nix-plans"));
    // As a build runs it, with none of the variables `cargo test` sets for the crate under test: the recorder keeps a
    // unit's Cargo variables that differ from its own start, so this crate's own version, were it a sample's, would be
    // taken for none.
    for (k, _) in std::env::vars() {
        if k.starts_with("CARGO_PKG_")
            || matches!(
                k.as_str(),
                "CARGO_MANIFEST_DIR" | "CARGO_MANIFEST_PATH" | "CARGO_CRATE_NAME" | "CARGO_PRIMARY_PACKAGE"
            )
        {
            c.env_remove(k);
        }
    }
    c.arg("record")
        .arg("--root")
        .arg(root)
        .arg("--out")
        .arg(plan);
    if compile_all {
        c.arg("--compile-all");
    }
    c.args([
        "--",
        "cargo",
        "build",
        "--release",
        "--offline",
        "--target",
        &host(),
        "-p",
        "app",
    ]);
    let out = c.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&fs::read(plan).unwrap()).unwrap()
}

#[test]
fn stand_ins_change_nothing_in_what_cargo_does() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("ws");
    toy(&root);
    let with_stand_ins = record(&root, &dir.path().join("a.json"), false);
    let compiled = record(&root, &dir.path().join("b.json"), true);
    assert_eq!(with_stand_ins, compiled);
    let program = root.join("target").join(host()).join("release").join("app");
    let ran = Command::new(program).output().unwrap();
    assert_eq!(
        String::from_utf8(ran.stdout).unwrap(),
        format!("{} 10 66\n", host())
    );
}

#[test]
fn the_plan_has_each_crate_its_build_script_and_its_run() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("ws");
    toy(&root);
    let p = record(&root, &dir.path().join("p.json"), false);
    let names: Vec<_> = p
        .units
        .iter()
        .map(|u| u.crate_name.as_str())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    assert_eq!(names, ["app", "build_script_build", "dep", "mac", "mid"]);
    let unit = |n: &str| p.units.iter().find(|u| u.crate_name == n).unwrap();
    let key = |n: &str| unit(n).key.clone();
    assert!(unit("mac").for_build_machine && unit("build_script_build").for_build_machine);
    assert!(
        unit("mid")
            .deps
            .iter()
            .any(|d| d.unit == key("dep") && d.needs == Needs::Metadata)
    );
    assert!(
        unit("mid")
            .deps
            .iter()
            .any(|d| d.unit == key("mac") && d.needs == Needs::Code)
    );
    assert!(
        unit("app")
            .deps
            .iter()
            .any(|d| d.unit == key("mid") && d.needs == Needs::Code)
    );
    assert_eq!(p.runs.len(), 1);
    assert_eq!(p.runs[0].script, key("build_script_build"));
    assert_eq!(unit("dep").env.get("OUT_DIR"), Some(&p.runs[0].out_dir));
    assert!(
        unit("dep")
            .args
            .windows(2)
            .any(|w| w[0] == "--cfg" && w[1] == "from_script"),
        "Cargo applied what the script printed"
    );
}

#[test]
fn a_recorded_plan_agrees_with_cargo_s_unit_graph_of_the_same_build() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("ws");
    toy(&root);
    let plan = dir.path().join("p.json");
    record(&root, &plan, false);
    let graph = Command::new("cargo")
        .args([
            "build",
            "--release",
            "--offline",
            "--target",
            &host(),
            "-p",
            "app",
            "--unit-graph",
            "-Z",
            "unstable-options",
        ])
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(
        graph.status.success(),
        "{}",
        String::from_utf8_lossy(&graph.stderr)
    );
    let graph_file = dir.path().join("graph.json");
    fs::write(&graph_file, &graph.stdout).unwrap();
    let validated = Command::new(env!("CARGO_BIN_EXE_cargo-nix-plans"))
        .args(["validate", "--plan"])
        .arg(&plan)
        .arg("--unit-graph")
        .arg(&graph_file)
        .output()
        .unwrap();
    assert!(
        validated.status.success(),
        "{}",
        String::from_utf8_lossy(&validated.stderr)
    );
}

/// Records `cargo` in `root` (its target directory as it is), sharing what a recording reuses through `reuse`.
/// And how many of the build machine's compiles and runs were reused, as the recorder says.
fn record_sharing(root: &Path, plan: &Path, reuse: &Path, cargo: &[&str]) -> (Plan, usize) {
    let out = Command::new(env!("CARGO_BIN_EXE_cargo-nix-plans"))
        .arg("record")
        .arg("--root")
        .arg(root)
        .arg("--out")
        .arg(plan)
        .arg("--keep")
        .arg(plan.with_extension("recording"))
        .arg("--reuse")
        .arg(reuse)
        .arg("--")
        .args(cargo)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(out.status.success(), "{said}");
    let reused = said
        .lines()
        .find_map(|l| l.strip_suffix(" of the build machine's compiles and runs reused"))
        .and_then(|l| l.rsplit("; ").next())
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("the recorder says what it reused: {said}"));
    (
        serde_json::from_slice(&fs::read(plan).unwrap()).unwrap(),
        reused,
    )
}

/// The toy, its build script also writing a line to `runs` each time it really runs, and its proc macro built on a library
/// of its own, compiled for the build machine too, as `clap_derive` is on `heck`.
fn toy_counting(root: &Path, runs: &Path) {
    toy(root);
    write(
        root,
        &[
            (
                "Cargo.toml",
                "[workspace]\nmembers = [\"dep\", \"mid\", \"mac\", \"app\", \"helper\"]\nresolver = \"2\"\n",
            ),
            (
                "helper/Cargo.toml",
                "[package]\nname = \"helper\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
            ),
            (
                "helper/src/lib.rs",
                "pub fn answer() -> &'static str { \"42u64\" }\n",
            ),
            (
                "mac/Cargo.toml",
                "[package]\nname = \"mac\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n[dependencies]\nhelper = { path = \"../helper\" }\n",
            ),
            (
                "mac/src/lib.rs",
                "use proc_macro::TokenStream;\n#[proc_macro]\npub fn answer(_: TokenStream) -> TokenStream { helper::answer().parse().unwrap() }\n",
            ),
        ],
    );
    let script = fs::read_to_string(root.join("dep/build.rs")).unwrap().replace(
        "fn main() {",
        &format!(
            "fn main() {{\n    use std::io::Write;\n    std::fs::OpenOptions::new().create(true).append(true).open({:?}).unwrap().write_all(b\"ran\\n\").unwrap();",
            runs
        ),
    );
    fs::write(root.join("dep/build.rs"), script).unwrap();
}

/// A package's plans are recorded one after another in one recording (docs/plans/build-what-changed/crate-derivations.md,
/// "Record once per package"): what the build machine compiles, and the build scripts' runs, are done once and reused by
/// the commands after, and each command's plan is the one it would be recorded alone.
#[test]
fn plans_recorded_one_after_another_are_each_the_plan_recorded_alone_and_share_the_build_machine_s_work()
 {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("ws");
    let runs = dir.path().join("runs.log");
    toy_counting(&root, &runs);
    let triple = host();
    let build: &[&str] = &[
        "cargo",
        "build",
        "--release",
        "--offline",
        "--target",
        &triple,
        "-p",
        "app",
    ];
    let check: &[&str] = &[
        "cargo",
        "check",
        "--release",
        "--offline",
        "--target",
        &triple,
        "-p",
        "app",
    ];
    let reuse = dir.path().join("reuse");
    let (_, first) = record_sharing(&root, &dir.path().join("build.json"), &reuse, build);
    assert_eq!(first, 0, "nothing was there to reuse");
    let (shared, reused) = record_sharing(&root, &dir.path().join("check.json"), &reuse, check);
    // The build script compiled, and its run. The proc macro and the library it is built on serve only crates for the
    // target, which a recording stands in for, so they are not compiled for real at all, and nothing of them is reused.
    assert_eq!(
        reused, 2,
        "what the build machine compiled and ran was done again"
    );
    assert_eq!(
        fs::read_to_string(&runs).unwrap(),
        "ran\n",
        "the build script ran again"
    );

    fs::remove_dir_all(root.join("target")).unwrap();
    let (alone, _) = record_sharing(
        &root,
        &dir.path().join("alone.json"),
        &dir.path().join("fresh"),
        check,
    );
    assert_eq!(shared, alone);
    assert_eq!(fs::read_to_string(&runs).unwrap(), "ran\nran\n");
}

/// The toy counting its runs, its build script built with a library and a proc macro of its own as build dependencies,
/// as a build script built on `cc` and `serde_derive` is.
fn toy_building(root: &Path, runs: &Path) {
    toy_counting(root, runs);
    write(
        root,
        &[
            (
                "Cargo.toml",
                "[workspace]\nmembers = [\"dep\", \"mid\", \"mac\", \"app\", \"helper\", \"bhelp\", \"bmac\"]\nresolver = \"2\"\n",
            ),
            (
                "bhelp/Cargo.toml",
                "[package]\nname = \"bhelp\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
            ),
            ("bhelp/src/lib.rs", "pub fn seven() -> u32 { 7 }\n"),
            (
                "bmac/Cargo.toml",
                "[package]\nname = \"bmac\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n",
            ),
            (
                "bmac/src/lib.rs",
                "use proc_macro::TokenStream;\n#[proc_macro]\npub fn cfg_name(_: TokenStream) -> TokenStream { \"\\\"from_script\\\"\".parse().unwrap() }\n",
            ),
        ],
    );
    let manifest = fs::read_to_string(root.join("dep/Cargo.toml")).unwrap()
        + "[build-dependencies]\nbhelp = { path = \"../bhelp\" }\nbmac = { path = \"../bmac\" }\n";
    fs::write(root.join("dep/Cargo.toml"), manifest).unwrap();
    let script = fs::read_to_string(root.join("dep/build.rs"))
        .unwrap()
        .replace(
            "\"cargo:rustc-cfg=from_script\")",
            "\"cargo:rustc-cfg={}\", bmac::cfg_name!())",
        )
        .replace(
            "\"pub const GEN: u32 = 7;\"",
            "format!(\"pub const GEN: u32 = {};\", bhelp::seven())",
        );
    fs::write(root.join("dep/build.rs"), script).unwrap();
}

/// Records the toy as `record` does, keeping the recording at `keep`: each crate compiled for the build machine, and
/// whether it was compiled for real.
fn compiled_for_the_build_machine(
    root: &Path,
    plan: &Path,
    keep: &Path,
) -> std::collections::BTreeMap<String, bool> {
    let _ = fs::remove_dir_all(root.join("target"));
    let out = Command::new(env!("CARGO_BIN_EXE_cargo-nix-plans"))
        .arg("record")
        .arg("--root")
        .arg(root)
        .arg("--out")
        .arg(plan)
        .arg("--keep")
        .arg(keep)
        .args([
            "--",
            "cargo",
            "build",
            "--release",
            "--offline",
            "--target",
            &host(),
            "-p",
            "app",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut compiled = std::collections::BTreeMap::new();
    for e in fs::read_dir(keep.join("lines")).unwrap() {
        let line: serde_json::Value =
            serde_json::from_slice(&fs::read(e.unwrap().path()).unwrap()).unwrap();
        if line["line"] != "compile" {
            continue;
        }
        let args: Vec<String> = serde_json::from_value(line["args"].clone()).unwrap();
        if args.iter().any(|a| a == "--target") {
            continue;
        }
        let name = args.windows(2).find(|w| w[0] == "--crate-name").unwrap()[1].clone();
        let package = line["env"]["CARGO_PKG_NAME"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        compiled.insert(
            format!("{package}/{name}"),
            line["compiled"].as_bool().unwrap(),
        );
    }
    compiled
}

/// A recording compiles for real only what a build script's run needs, as Cargo's unit graph of the same build says
/// before it starts: the script, and what it is built with, a proc macro included. A proc macro, and the library it is
/// built on, that serve only crates for the target are stood in for, as those crates are: the plan is the same, and the
/// program built from every crate compiled runs as before (docs/plans/build-what-changed/crate-derivations.md, step 12).
#[test]
fn only_what_a_build_script_s_run_needs_is_compiled_for_the_build_machine() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("ws");
    toy_building(&root, &dir.path().join("runs.log"));
    let compiled =
        compiled_for_the_build_machine(&root, &dir.path().join("p.json"), &dir.path().join("keep"));
    assert_eq!(
        compiled,
        [
            ("bhelp/bhelp", true),
            ("bmac/bmac", true),
            ("dep/build_script_build", true),
            ("helper/helper", false),
            ("mac/mac", false),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect()
    );
    let stood_in = record(&root, &dir.path().join("a.json"), false);
    let every = record(&root, &dir.path().join("b.json"), true);
    assert_eq!(stood_in, every);
    let program = root.join("target").join(host()).join("release").join("app");
    let ran = Command::new(program).output().unwrap();
    assert_eq!(
        String::from_utf8(ran.stdout).unwrap(),
        format!("{} 10 66\n", host())
    );
}
