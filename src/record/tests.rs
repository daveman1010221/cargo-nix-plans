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
use crate::call::{Call, read};

fn compile(args: &[&str]) -> Compile {
    match read(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>()) {
        Ok(Call::Compile(c)) => c,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_stand_in_writes_what_cargo_expects_and_says_so_as_rustc_would() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let out_text = out.to_string_lossy().to_string();
    let c = compile(&[
        "--crate-name",
        "dep",
        "src/lib.rs",
        "--crate-type",
        "lib",
        "--emit=dep-info,metadata,link",
        "-C",
        "extra-filename=-h",
        "--out-dir",
        &out_text,
        "--target",
        "t",
        "--json=diagnostic-rendered-ansi,artifacts",
    ]);
    let messages = stand_in(&c).unwrap();
    for f in ["libdep-h.rmeta", "libdep-h.rlib"] {
        assert_eq!(fs::read(out.join(f)).unwrap(), b"", "{f}");
    }
    let d = fs::read_to_string(out.join("dep-h.d")).unwrap();
    assert_eq!(
        d,
        format!("{}/dep-h.d: src/lib.rs\n\nsrc/lib.rs:\n", out_text)
    );
    assert_eq!(messages.len(), 3);
    let m: serde_json::Value = serde_json::from_str(&messages[1]).unwrap();
    assert_eq!(m["$message_type"], "artifact");
    assert_eq!(m["emit"], "metadata");
    assert_eq!(m["artifact"], format!("{out_text}/libdep-h.rmeta"));
}

#[test]
fn a_stand_in_not_asked_for_messages_gives_none() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().to_string_lossy().to_string();
    let c = compile(&[
        "--crate-name",
        "app",
        "src/main.rs",
        "--crate-type",
        "bin",
        "--emit=link",
        "--out-dir",
        &out,
    ]);
    assert!(stand_in(&c).unwrap().is_empty());
    assert!(dir.path().join("app").exists());
}

#[test]
fn what_changed_leaves_out_what_cargo_was_given_and_recordings_own() {
    let base: BTreeMap<String, String> = [("PATH", "/bin"), ("HOME", "/h")]
        .into_iter()
        .map(|(k, v)| (k.into(), v.into()))
        .collect();
    let now = [
        ("PATH", "/bin"),
        ("HOME", "/other"),
        ("CARGO_PKG_NAME", "dep"),
        ("CARGO_NIX_PLANS_FILE", "/r"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()));
    let got = changed(&base, now);
    assert_eq!(got.keys().collect::<Vec<_>>(), ["CARGO_PKG_NAME", "HOME"]);
}

#[test]
fn a_line_reads_back_as_written() {
    let line = Line::Run {
        script: "/t/build_script_build".into(),
        args: vec![],
        cwd: "/w/dep".into(),
        env: [("OUT_DIR".to_string(), "/t/out".to_string())].into(),
        stdout: "cargo:rustc-cfg=x\n".into(),
        status: 0,
        manifest_dir_real: "/w/dep".into(),
    };
    let text = serde_json::to_string(&line).unwrap();
    assert_eq!(serde_json::from_str::<Line>(&text).unwrap(), line);
    assert!(serde_json::from_str::<Line>(r#"{"line":"run","script":"x","extra":1}"#).is_err());
}
