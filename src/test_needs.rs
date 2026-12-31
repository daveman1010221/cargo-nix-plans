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

//! What a test does when the machine running it has not what it needs (docs/plans/build-tests.md, part one, step 4).
//!
//! On a developer's machine a test may lack something only some machines have (a Nix store, a GPU, a model, a kernel
//! feature): it says so in one line, [`SKIPPED`] and what it lacks, and returns, passing having checked nothing. In the
//! build it may not: every test the build runs is either given what it needs or declared to need it in its crate's
//! `tests.dhall`, and a declared test is not run at all. So in the build ([`IN_BUILD`] set to `1`, as each test run's
//! derivation sets it) a test that reaches [`skip`] fails, naming what it lacked, rather than pass having checked
//! nothing. The build's judge (polar-build-plan, `tested`) reads the same line ([`said`]) and fails a test that said it
//! skipped where the variable was not set, so neither way does a skip pass in the build unnamed.
//!
//! The one way a test skips, used by every test that can (a test with a skip of its own would pass in the build).

use std::fmt;
use std::path::PathBuf;

/// What a test that skipped prints at the start of a line of its output, then what it lacked:
/// `polar-test-skipped: <what>`.
pub const SKIPPED: &str = "polar-test-skipped:";

/// The variable a test run in the build is given, set to `1` (build-plan.nix, each test run's derivation): where it is,
/// a test that lacks what it needs fails.
pub const IN_BUILD: &str = "POLAR_TESTS_IN_BUILD";

/// The line a test that skipped for want of `what` prints: [`SKIPPED`], then what it lacked on one line.
pub fn line(what: &str) -> String {
    let what = what.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("{SKIPPED} {what}")
}

/// What a test's output says it skipped for want of: the rest of its first line that starts, past any indentation,
/// with [`SKIPPED`]; none when no line does.
pub fn said(output: &str) -> Option<String> {
    output
        .lines()
        .find_map(|l| l.trim_start().strip_prefix(SKIPPED))
        .map(|what| what.trim().to_string())
}

/// Whether this process is a test run by the build ([`IN_BUILD`] is `1`).
#[allow(
    clippy::disallowed_methods,
    reason = "the build's test run sets the variable in a test's environment; a test reads nothing else of it"
)]
pub fn in_build() -> bool {
    std::env::var_os(IN_BUILD).is_some_and(|v| v == "1")
}

/// What the build says of a test that lacked `what`: it fails, naming it and where a need is declared.
pub fn refusal(what: &str) -> String {
    format!(
        "{what}: a test the build runs is given what it needs or declared to need it, in its crate's tests.dhall \
         (docs/plans/build-tests.md), and this one is neither"
    )
}

/// The test cannot run here for want of `what`: on a developer's machine it says so ([`line`], on standard error,
/// which the test harness keeps with the test) and the caller returns; in the build ([`in_build`]) it panics, so the
/// test fails naming what it lacked. The caller returns straight after: `skip("…"); return;`.
#[track_caller]
pub fn skip(what: impl fmt::Display) {
    skip_where(in_build(), &what.to_string());
}

/// [`skip`], told whether this is the build.
#[track_caller]
#[allow(
    clippy::print_stderr,
    reason = "a test's standard error is what its harness keeps with it, and the judge reads the line there"
)]
pub fn skip_where(in_build: bool, what: &str) {
    match decided(in_build, what) {
        Ok(said) => eprintln!("{said}"),
        Err(refused) => panic!("{refused}"),
    }
}

/// What a skip for want of `what` does, told whether this is the build: the line it prints, or the failure it is.
pub fn decided(in_build: bool, what: &str) -> Result<String, String> {
    if in_build {
        Err(refusal(what))
    } else {
        Ok(line(what))
    }
}

/// The program `name` where the `PATH` has it (the first executable file of that name), or, where it has none, a
/// [`skip`] saying so and none: `let Some(nix) = program("nix") else { return };`.
#[track_caller]
#[allow(
    clippy::disallowed_methods,
    reason = "a test finds a program as a shell would, on the PATH its caller gave it"
)]
pub fn program(name: &str) -> Option<PathBuf> {
    let found = std::env::var_os("PATH").and_then(|path| on_path(&path, name));
    if found.is_none() {
        skip(format!("{name} is not on the PATH"));
    }
    found
}

/// The first executable file named `name` in the directories of `path` (a `PATH`'s value).
pub fn on_path(path: &std::ffi::OsStr, name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    std::env::split_paths(path)
        .map(|dir| dir.join(name))
        .find(|p| {
            std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Off the build a skip prints its line and returns. Not by calling it: a test of this crate that printed the line
    /// would be a test that said it skipped, and the build's judge fails one (found so on the development cluster).
    #[test]
    fn off_the_build_a_skip_says_so_and_returns() {
        assert_eq!(
            decided(false, "a GPU"),
            Ok("polar-test-skipped: a GPU".to_string())
        );
        assert_eq!(decided(true, "a GPU"), Err(refusal("a GPU")));
    }

    #[test]
    fn in_the_build_a_skip_fails_naming_what_it_lacked() {
        let failed = std::panic::catch_unwind(|| skip_where(true, "nix is not on the PATH"))
            .expect_err("a skip in the build fails the test");
        let said = failed.downcast_ref::<String>().expect("a message").clone();
        assert!(said.starts_with("nix is not on the PATH: "), "{said}");
        assert!(said.contains("tests.dhall"), "{said}");
    }

    #[test]
    fn the_line_is_the_marker_then_what_was_lacked() {
        assert_eq!(line("a GPU"), "polar-test-skipped: a GPU");
        assert_eq!(
            said("ran\n  polar-test-skipped: a GPU\nmore"),
            Some("a GPU".into())
        );
        assert_eq!(said("skipped: a GPU"), None);
        // The first line that says so.
        assert_eq!(
            said("polar-test-skipped: nix\npolar-test-skipped: a GPU"),
            Some("nix".into())
        );
    }

    #[test]
    fn a_program_is_an_executable_file_of_its_name_on_the_path() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let (first, second) = (dir.path().join("first"), dir.path().join("second"));
        std::fs::create_dir_all(&first).unwrap();
        // Not executable, then a directory of the name: neither is the program.
        std::fs::write(first.join("tool"), "").unwrap();
        std::fs::create_dir_all(second.join("other")).unwrap();
        std::fs::write(second.join("tool"), "").unwrap();
        std::fs::set_permissions(second.join("tool"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
        let path = std::env::join_paths([&first, &second]).unwrap();
        assert_eq!(on_path(&path, "tool"), Some(second.join("tool")));
        assert_eq!(on_path(&path, "other"), None);
        assert_eq!(on_path(&path, "absent"), None);
    }
}
