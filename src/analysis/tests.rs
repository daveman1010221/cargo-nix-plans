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

fn unit(key: &str, crate_name: &str, args: &[&str]) -> Unit {
    Unit {
        key: key.into(),
        crate_name: crate_name.into(),
        crate_types: vec!["lib".into()],
        for_build_machine: false,
        args: args.iter().map(|a| a.to_string()).collect(),
        env: Default::default(),
        cwd: "/build/source".into(),
        out_dir: "/build/source/target/out".into(),
        outputs: vec![],
        crate_dir: "/build/source/kubernetes/observe".into(),
        deps: vec![],
        runs: vec![],
    }
}

#[test]
fn a_unit_s_role_is_its_target_s_kind() {
    let lib = unit(
        "l",
        "kube_observer",
        &["--crate-type", "lib", "kubernetes/observe/src/lib.rs"],
    );
    let test = unit(
        "t",
        "kube_observer",
        &["--test", "kubernetes/observe/src/lib.rs"],
    );
    let it = unit(
        "i",
        "props",
        &["--crate-type", "bin", "kubernetes/observe/tests/props.rs"],
    );
    let example = unit(
        "e",
        "demo",
        &[
            "--crate-type",
            "bin",
            "/build/source/kubernetes/observe/examples/demo.rs",
        ],
    );
    let script = unit(
        "s",
        "build_script_build",
        &["--crate-type", "bin", "kubernetes/observe/build.rs"],
    );
    assert_eq!(role(&lib), Role::Normal);
    assert_eq!(role(&test), Role::Dev);
    assert_eq!(role(&it), Role::Dev);
    assert_eq!(role(&example), Role::Dev);
    assert_eq!(role(&script), Role::Build);
}

#[test]
fn a_unit_s_externs_are_the_crates_it_is_given_by_name() {
    let u = unit(
        "l",
        "x",
        &[
            "--extern",
            "serde=/p/libserde.rmeta",
            "--extern",
            "proc_macro",
            "--cfg",
            "x",
        ],
    );
    assert_eq!(
        externs(&u),
        BTreeSet::from(["serde".to_string(), "proc_macro".into()])
    );
}

#[test]
fn what_clippy_says_is_read_as_findings_and_the_crates_it_did_not_use() {
    let said = [
        r#"{"$message_type":"artifact","artifact":"/x.rmeta","emit":"metadata"}"#,
        r#"{"$message_type":"diagnostic","message":"using `clone` on type `u32` which implements the `Copy` trait","code":{"code":"clippy::clone_on_copy","explanation":null},"level":"error","spans":[{"file_name":"kubernetes/observe/src/main.rs","line_start":31,"is_primary":true,"text":[{"text":"    let n = m.clone();","highlight_start":13,"highlight_end":22}]}],"children":[],"rendered":"error: ..."}"#,
        r#"{"$message_type":"diagnostic","message":"aborting due to 1 previous error","code":null,"level":"error","spans":[],"children":[],"rendered":"error: aborting"}"#,
        r#"{"$message_type":"unused_extern","lint_level":"force-warn","unused_extern_names":["polar_scudo"]}"#,
        "not json",
    ]
    .join("\n");
    let read = said_of(&said);
    assert_eq!(read.unused, BTreeSet::from(["polar_scudo".to_string()]));
    assert_eq!(
        read.diagnostics,
        [Diagnostic {
            level: "error".into(),
            code: "clippy::clone_on_copy".into(),
            message: "using `clone` on type `u32` which implements the `Copy` trait".into(),
            file: "kubernetes/observe/src/main.rs".into(),
            line: 31,
            text: "    let n = m.clone();".into(),
        }]
    );
}

fn result(role: Role, given: &[&str], unused: &[&str]) -> UnitResult {
    UnitResult {
        key: format!("{role:?}-{}", given.join(",")),
        role,
        externs: given.iter().map(|s| s.to_string()).collect(),
        unused: unused.iter().map(|s| s.to_string()).collect(),
        diagnostics: vec![],
        status: 0,
    }
}

#[test]
fn a_dependency_is_unused_only_when_every_target_of_its_kind_given_it_says_so() {
    let declared = Declared {
        normal: BTreeSet::from(["polar_scudo".into(), "anyhow".into(), "hex".into()]),
        dev: BTreeSet::from(["proptest".into()]),
        build: BTreeSet::new(),
    };
    let units = [
        // The library leaves polar_scudo to the binary, which uses it; nothing uses anyhow; only a test uses hex.
        result(
            Role::Normal,
            &["polar_scudo", "anyhow", "hex"],
            &["polar_scudo", "anyhow", "hex"],
        ),
        result(
            Role::Normal,
            &["polar_scudo", "anyhow", "hex"],
            &["anyhow", "hex"],
        ),
        result(
            Role::Dev,
            &["polar_scudo", "anyhow", "hex", "proptest"],
            &["polar_scudo", "anyhow"],
        ),
    ];
    let f = findings("p", &declared, &units, &BTreeSet::new(), &BTreeSet::new());
    assert_eq!(
        f.unused,
        [
            Unused {
                kind: Role::Normal,
                name: "anyhow".into()
            },
            Unused {
                kind: Role::Normal,
                name: "hex".into()
            },
        ]
    );
    assert!(f.fails());
}

/// The secrets tripwire (docs/plans/secrets.md, step 8): every member's tests are given `polar_secret` with its
/// `tripwire` feature, which arms the tripwire for the whole test binary, and none need name it. A build
/// (2026-12-19) found it unused in 109 packages. A dependency declared as given for its features
/// (`dependencies-by-feature.txt`) is no finding of that kind, unused by every target or not; any other still is, and
/// the same name of another kind still is.
#[test]
fn a_dependency_given_for_its_features_is_not_unused_though_no_target_names_it() {
    let declared = Declared {
        normal: BTreeSet::from(["polar_secret".into()]),
        dev: BTreeSet::from(["polar_secret".into(), "proptest".into()]),
        build: BTreeSet::new(),
    };
    let units = [
        result(Role::Normal, &["polar_secret"], &["polar_secret"]),
        result(
            Role::Dev,
            &["polar_secret", "proptest"],
            &["polar_secret", "proptest"],
        ),
    ];
    let by_feature = BTreeSet::from([Unused {
        kind: Role::Dev,
        name: "polar_secret".into(),
    }]);
    let f = findings("p", &declared, &units, &BTreeSet::new(), &by_feature);
    assert_eq!(
        f.unused,
        [
            Unused {
                kind: Role::Normal,
                name: "polar_secret".into()
            },
            Unused {
                kind: Role::Dev,
                name: "proptest".into()
            },
        ]
    );
}

/// As the build writes it (build-plan.nix, `analysisWith`, from workspace.nix's reading of the declaration): each a kind
/// and a name; an input that names none has none.
#[test]
fn the_build_gives_the_dependencies_given_for_their_features_by_kind_and_name() {
    let input: Input = serde_json::from_value(serde_json::json!({
        "package": "p", "plan": "/plan.json", "declared": {}, "units": {},
        "by_feature": [{"kind": "dev", "name": "polar_secret"}],
    }))
    .unwrap();
    assert_eq!(
        input.by_feature,
        BTreeSet::from([Unused {
            kind: Role::Dev,
            name: "polar_secret".into()
        }])
    );
    let none: Input = serde_json::from_value(serde_json::json!({
        "package": "p", "plan": "/plan.json", "declared": {}, "units": {},
    }))
    .unwrap();
    assert!(none.by_feature.is_empty());
}

#[test]
fn a_package_with_no_finding_passes_and_a_failed_run_with_nothing_said_fails() {
    let declared = Declared::default();
    let clean = findings(
        "p",
        &declared,
        &[result(Role::Normal, &[], &[])],
        &BTreeSet::new(),
        &BTreeSet::new(),
    );
    assert!(!clean.fails(), "{clean}");
    let mut broken = result(Role::Normal, &[], &[]);
    broken.status = 1;
    let f = findings(
        "p",
        &declared,
        &[broken],
        &BTreeSet::new(),
        &BTreeSet::new(),
    );
    assert!(f.fails());
    assert_eq!(f.failed, ["Normal-".to_string()]);
}

fn said(code: &str) -> Diagnostic {
    Diagnostic {
        level: "error".into(),
        code: code.into(),
        message: "m".into(),
        file: "src/x.rs".into(),
        line: 1,
        text: String::new(),
    }
}

#[test]
fn a_restriction_lint_is_a_finding_in_the_package_own_code_and_not_in_its_tests_or_build_script() {
    let restricted = BTreeSet::from(["clippy::print_stdout".to_string()]);
    let unit = |role: Role, codes: &[&str]| UnitResult {
        key: format!("{role:?}"),
        role,
        externs: BTreeSet::new(),
        unused: BTreeSet::new(),
        diagnostics: codes.iter().map(|c| said(c)).collect(),
        status: if codes.is_empty() { 0 } else { 1 },
    };
    let f = findings(
        "p",
        &Declared::default(),
        &[
            unit(Role::Normal, &["clippy::print_stdout"]),
            unit(
                Role::Dev,
                &["clippy::print_stdout", "clippy::needless_return"],
            ),
            unit(Role::Build, &["clippy::print_stdout"]),
        ],
        &restricted,
        &BTreeSet::new(),
    );
    let found: Vec<(&str, &str)> = f
        .lints
        .iter()
        .map(|l| (l.unit.as_str(), l.diagnostic.code.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("Dev", "clippy::needless_return"),
            ("Normal", "clippy::print_stdout")
        ]
    );
    assert!(
        f.failed.is_empty(),
        "the build script's run failed for a lint that does not hold for it, not for nothing said: {f}"
    );
}

#[test]
fn a_feature_set_the_package_does_not_compile_with_is_a_finding_with_what_the_compiler_said() {
    let error = r#"{"$message_type":"diagnostic","message":"cannot find type `Graph` in this scope","code":{"code":"E0412","explanation":null},"level":"error","spans":[{"file_name":"p/src/lib.rs","line_start":7,"is_primary":true,"text":[{"text":"fn g() -> Graph {"}]}],"children":[],"rendered":"error"}"#;
    let warned = r#"{"$message_type":"diagnostic","message":"unused variable","code":{"code":"unused_variables","explanation":null},"level":"warning","spans":[{"file_name":"p/src/lib.rs","line_start":3,"is_primary":true,"text":[{"text":"let x = 1;"}]}],"children":[],"rendered":"warning"}"#;
    assert_eq!(
        combination_of("graph", &[(0, warned), (101, error)]),
        Some(FailedCombination {
            features: "graph".into(),
            errors: vec![Diagnostic {
                level: "error".into(),
                code: "E0412".into(),
                message: "cannot find type `Graph` in this scope".into(),
                file: "p/src/lib.rs".into(),
                line: 7,
                text: "fn g() -> Graph {".into(),
            }],
        }),
        "the error is kept, the warning is not: a set is checked, not linted"
    );
    assert_eq!(combination_of("(default)", &[(0, warned)]), None);
    assert_eq!(
        combination_of("x", &[(1, "")]).map(|c| c.errors.len()),
        Some(0),
        "a failure with nothing said fails all the same"
    );
}
