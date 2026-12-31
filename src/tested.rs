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

//! A package's tests from its test plan (docs/plans/build-tests.md, part one): each test binary of the plan run in a
//! derivation of its own (build-plan.nix, `tests`), which keeps what libtest said of every test whatever it says, the
//! runs joined here into the package's results (`join`), and every package's results judged in one place (`judge`).
//!
//! A judgement fails on a test that failed; on a test that never finished (started, or listed, and no result: a crash,
//! an abort, a run stopped at its bound), or a run that did not end as libtest ends one; on a test that said it skipped
//! for want of something (the shared helper's [`SKIPPED`] line) and was not declared to need it; and on a declaration
//! naming a test that does not exist, so a declaration cannot go stale. A declared test is not run, and is named as not
//! run, with its need. What a test binary reads outside its crate as it runs (a directory, `Read`) is declared in the
//! same file; a read naming a binary the package has not is stale too.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// What the shared skip helper (polar-test-needs) prints, at the start of a line of a test's output, when a test has not
/// what it needs: `polar-test-skipped: <what>`. A test that says so and is not declared to need it fails the judgement:
/// it checked nothing and would have passed. One definition, the helper's, so the two cannot drift apart.
pub use crate::test_needs::SKIPPED;

/// A test binary of a package, named as Cargo selects it (`cargo test --lib`, `--bin <name>`, `--test <name>`): the
/// library's tests, a program's, or those of a target under `tests/` (its name, the file's stem unless the manifest
/// names it). Named so, a library's run and a file `tests/lib.rs` are two binaries (cassini-tracing has both).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Lib,
    Bin(String),
    Test(String),
}

impl Target {
    /// The binary's own name: `lib`, or the program's or test target's name. A binary with its own harness is one test
    /// of this name.
    pub fn name(&self) -> &str {
        match self {
            Target::Lib => "lib",
            Target::Bin(n) | Target::Test(n) => n,
        }
    }
}

/// As Cargo's command line selects it: `--lib`, `--bin <name>`, `--test <name>`.
impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Target::Lib => write!(f, "--lib"),
            Target::Bin(n) => write!(f, "--bin {n}"),
            Target::Test(n) => write!(f, "--test {n}"),
        }
    }
}

/// Read as [`Target`]'s `Display` writes it.
impl std::str::FromStr for Target {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let named = |n: &str| {
            (!n.is_empty() && !n.contains(char::is_whitespace))
                .then(|| n.to_string())
                .ok_or_else(|| format!("`{s}` names no target"))
        };
        match s.split_once(' ') {
            None if s == "--lib" => Ok(Target::Lib),
            Some(("--bin", n)) => Ok(Target::Bin(named(n)?)),
            Some(("--test", n)) => Ok(Target::Test(named(n)?)),
            _ => Err(format!(
                "`{s}` is no test binary as Cargo selects one (--lib, --bin <name>, --test <name>)"
            )),
        }
    }
}

/// What a declared test needs that a build cannot give it yet: a service (a graph database), or something of the
/// machine (a GPU, a model, a Nix store, a kernel feature).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Need {
    Service(String),
    Machine(String),
}

impl fmt::Display for Need {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Need::Service(s) => write!(f, "service {s}"),
            Need::Machine(m) => write!(f, "machine {m}"),
        }
    }
}

/// A declaration of what some of a package's tests need, as the crate's `tests.dhall` says it: the need, the test
/// binary (`target`, as Cargo selects it), and within it the tests, by libtest path prefixes (`within`; none, the whole
/// binary).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Declaration {
    pub need: Need,
    pub target: Target,
    #[serde(default)]
    pub within: Vec<String>,
}

impl Declaration {
    /// Whether it declares the test `name` of the binary `target`.
    pub fn covers(&self, target: &Target, name: &str) -> bool {
        self.target == *target
            && (self.within.is_empty() || self.within.iter().any(|p| under(p, name)))
    }
}

/// Whether the test `name` is `prefix` or a test under it, by libtest's path (`a::b` is under `a`, `ab` is not).
pub fn under(prefix: &str, name: &str) -> bool {
    name == prefix
        || name
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with("::"))
}

/// Directories outside its crate a test binary reads as it runs (its crate's `tests.dhall`, `reads`), each named from the
/// workspace's root (`polar-projection/examples`; `.`, the workspace itself; `../../infra/seeds`, the repository's): its
/// run is given each, whole, at its place, and is kept by what they hold. A single file is read with `include_str!` or
/// `include_bytes!` instead, so the test's compile has it and nobody lists it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Read {
    pub target: Target,
    pub paths: Vec<String>,
}

/// What a crate's `tests.dhall` declares: what some of its tests need that the build cannot give (`needs`), and the
/// directories outside the crate its test binaries read (`reads`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Declared {
    pub needs: Vec<Declaration>,
    pub reads: Vec<Read>,
}

/// The reads naming a binary none of `runs` is: stale, as a declaration naming no test is. In the order they came in.
pub fn unread(runs: &[Ran], reads: &[Read]) -> Vec<Read> {
    reads
        .iter()
        .filter(|r| !runs.iter().any(|ran| ran.target == r.target))
        .cloned()
        .collect()
}

/// Whose harness a test binary has: libtest's, which reports each test as JSON, or its own (`harness = false`), whose
/// whole run is its one test, passing when it exits 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Harness {
    Libtest,
    Own,
}

/// What a run's derivation kept: libtest's events (`--format json`, one a line), its list of the binary's tests
/// (`--list --format terse`), the run's exit status, and what the run wrote outside its events (its standard error;
/// for a binary with its own harness, everything it wrote).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    pub target: Target,
    pub harness: Harness,
    pub status: i32,
    pub events: String,
    pub list: String,
    pub output: String,
}

/// A test's outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Passed,
    Ignored,
    /// Declared to need what the build cannot give it, and not run.
    NotRun,
    Failed,
    /// Started, or listed, and never given a result.
    Unfinished,
    /// Passed having said it skipped for want of something it is not declared to need.
    SaidSkipped,
}

impl Outcome {
    pub fn fails(self) -> bool {
        matches!(
            self,
            Outcome::Failed | Outcome::Unfinished | Outcome::SaidSkipped
        )
    }
}

/// One test's result: kept with what it printed when it fails the judgement, and with its need when it was not run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TestResult {
    pub target: Target,
    pub name: String,
    pub outcome: Outcome,
    /// Seconds, as libtest reports them (`--report-time`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub need: Option<Need>,
}

/// One run of a test binary: whether it ended as its harness ends a run (libtest's last event, and an exit that agrees
/// with what its tests did), and what it wrote outside its events when it did not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunResult {
    pub target: Target,
    pub harness: Harness,
    pub status: i32,
    pub sound: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
}

/// A declaration's part that names no test: its target, when the package has no such test binary (`prefix` none), or
/// one of its prefixes, when no test of the binary is under it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Stale {
    pub declaration: Declaration,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
}

/// A package's results: every test of every run, by target and name; every run; every stale declaration; and every
/// read naming a binary the package has not.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Results {
    pub package: String,
    pub tests: Vec<TestResult>,
    pub runs: Vec<RunResult>,
    #[serde(default)]
    pub stale: Vec<Stale>,
    #[serde(default)]
    pub stale_reads: Vec<Read>,
}

impl Results {
    pub fn fails(&self) -> bool {
        self.tests.iter().any(|t| t.outcome.fails())
            || self.runs.iter().any(|r| !r.sound)
            || !self.stale.is_empty()
            || !self.stale_reads.is_empty()
    }
}

/// One of libtest's events, as far as the join reads them.
#[derive(Debug, Clone, PartialEq)]
enum Event {
    SuiteEnded,
    Started(String),
    Result {
        name: String,
        outcome: Outcome,
        time: Option<f64>,
        output: String,
    },
}

/// libtest's events (`--format json`), one a line; a line that is no event of a test or the suite (a program a test
/// started, writing to the run's standard output) is passed over.
fn events(text: &str) -> Vec<Event> {
    #[derive(Deserialize)]
    struct Line {
        #[serde(rename = "type")]
        kind: String,
        event: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        exec_time: Option<f64>,
        #[serde(default)]
        stdout: Option<String>,
        #[serde(default)]
        message: Option<String>,
    }
    text.lines()
        .filter_map(|l| serde_json::from_str::<Line>(l).ok())
        .filter_map(|l| match (l.kind.as_str(), l.event.as_str(), l.name) {
            ("suite", "ok" | "failed", _) => Some(Event::SuiteEnded),
            ("test" | "bench", "started", Some(name)) => Some(Event::Started(name)),
            ("test" | "bench", e, Some(name)) => {
                let outcome = match e {
                    "ok" => Outcome::Passed,
                    "ignored" => Outcome::Ignored,
                    "failed" => Outcome::Failed,
                    // `timeout` warns that a test runs long; its result comes after.
                    _ => return None,
                };
                let mut output = l.stdout.unwrap_or_default();
                if let Some(m) = l.message {
                    output.push_str(&m);
                }
                Some(Event::Result {
                    name,
                    outcome,
                    time: l.exec_time,
                    output,
                })
            }
            _ => None,
        })
        .collect()
}

/// The tests libtest lists (`--list --format terse`: `<name>: test`, or `: bench`).
fn listed(text: &str) -> BTreeSet<String> {
    text.lines()
        .filter_map(|l| {
            l.strip_suffix(": test")
                .or_else(|| l.strip_suffix(": bench"))
        })
        .map(str::to_string)
        .collect()
}

/// What a test said it skipped for want of: the rest of its first line that starts with [`SKIPPED`].
pub fn said_skipped(output: &str) -> Option<String> {
    crate::test_needs::said(output)
}

/// A package's results from its runs and its declarations, whatever order the runs, their events, and the declarations
/// come in. Every test a run lists or reports has one result: not run when declared (whatever the run said of it), else
/// what libtest reported (a passing test that said it skipped, [`Outcome::SaidSkipped`]; of two results, the one that
/// fails), else unfinished. A run is sound when its harness ended it, and its exit says what its tests did: 0 exactly
/// when none failed.
pub fn join(package: &str, runs: &[Ran], declared: &[Declaration]) -> Results {
    let mut tests = Vec::new();
    let mut run_results = Vec::new();
    let mut names: BTreeMap<&Target, BTreeSet<String>> = BTreeMap::new();
    for r in runs {
        let declaration = |name: &str| declared.iter().filter(|d| d.covers(&r.target, name)).min();
        match r.harness {
            Harness::Own => {
                let name = r.target.name().to_string();
                names.entry(&r.target).or_default().insert(name.clone());
                let result = match declaration(&name) {
                    Some(d) => not_run(&r.target, &name, d),
                    None => {
                        let outcome = if r.status == 0 {
                            Outcome::Passed
                        } else {
                            Outcome::Failed
                        };
                        TestResult {
                            target: r.target.clone(),
                            name,
                            outcome,
                            time: None,
                            output: outcome.fails().then(|| r.output.clone()),
                            need: None,
                        }
                    }
                };
                tests.push(result);
                run_results.push(RunResult {
                    target: r.target.clone(),
                    harness: r.harness,
                    status: r.status,
                    sound: true,
                    output: None,
                });
            }
            Harness::Libtest => {
                let evs = events(&r.events);
                let ended = evs.contains(&Event::SuiteEnded);
                let mut results: BTreeMap<String, (Outcome, Option<f64>, String)> = BTreeMap::new();
                let mut all = listed(&r.list);
                for e in &evs {
                    match e {
                        Event::Started(n) => {
                            all.insert(n.clone());
                        }
                        Event::Result {
                            name,
                            outcome,
                            time,
                            output,
                        } => {
                            all.insert(name.clone());
                            let candidate = (*outcome, *time, output.clone());
                            let keep = match results.get(name) {
                                None => true,
                                Some(held) => worse(&candidate, held),
                            };
                            if keep {
                                results.insert(name.clone(), candidate);
                            }
                        }
                        Event::SuiteEnded => {}
                    }
                }
                for name in &all {
                    let result = if let Some(d) = declaration(name) {
                        not_run(&r.target, name, d)
                    } else if let Some((outcome, time, output)) = results.get(name) {
                        let skipped = (*outcome == Outcome::Passed)
                            .then(|| said_skipped(output))
                            .flatten();
                        let outcome = if skipped.is_some() {
                            Outcome::SaidSkipped
                        } else {
                            *outcome
                        };
                        TestResult {
                            target: r.target.clone(),
                            name: name.clone(),
                            outcome,
                            time: *time,
                            output: outcome.fails().then(|| output.clone()),
                            need: None,
                        }
                    } else {
                        TestResult {
                            target: r.target.clone(),
                            name: name.clone(),
                            outcome: Outcome::Unfinished,
                            time: None,
                            output: None,
                            need: None,
                        }
                    };
                    tests.push(result);
                }
                // What libtest reported failing, declared or not: the exit says what the harness saw.
                let failed = results.values().any(|(o, _, _)| *o == Outcome::Failed);
                let sound = ended && ((r.status == 0) == !failed);
                run_results.push(RunResult {
                    target: r.target.clone(),
                    harness: r.harness,
                    status: r.status,
                    sound,
                    output: (!sound).then(|| r.output.clone()),
                });
                names.entry(&r.target).or_default().extend(all);
            }
        }
    }
    let mut stale = Vec::new();
    for d in declared {
        match names.get(&d.target) {
            None => stale.push(Stale {
                declaration: d.clone(),
                prefix: None,
            }),
            Some(ns) => {
                for p in &d.within {
                    if !ns.iter().any(|n| under(p, n)) {
                        stale.push(Stale {
                            declaration: d.clone(),
                            prefix: Some(p.clone()),
                        });
                    }
                }
            }
        }
    }
    tests.sort_by(|a, b| (&a.target, &a.name).cmp(&(&b.target, &b.name)));
    run_results.sort_by(|a, b| a.target.cmp(&b.target).then(a.status.cmp(&b.status)));
    stale.sort();
    stale.dedup();
    Results {
        package: package.to_string(),
        tests,
        runs: run_results,
        stale,
        stale_reads: Vec::new(),
    }
}

/// Of two results of one test, whether `a` is kept over `b`: the one that fails; of two alike, the one ordered last,
/// so the order they came in decides nothing.
fn worse(a: &(Outcome, Option<f64>, String), b: &(Outcome, Option<f64>, String)) -> bool {
    let key = |x: &(Outcome, Option<f64>, String)| {
        (
            x.0.fails(),
            x.0,
            x.2.clone(),
            x.1.map(f64::to_bits).unwrap_or(0),
        )
    };
    key(a) > key(b)
}

fn not_run(target: &Target, name: &str, d: &Declaration) -> TestResult {
    TestResult {
        target: target.clone(),
        name: name.to_string(),
        outcome: Outcome::NotRun,
        time: None,
        output: None,
        need: Some(d.need.clone()),
    }
}

/// Every package's results judged together: the totals, and everything that fails the judgement, named.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Judgement {
    pub totals: Totals,
    /// Each test that fails the judgement, with its package.
    pub failing: Vec<(String, TestResult)>,
    /// Each run that did not end as its harness ends one, with its package.
    pub unsound: Vec<(String, RunResult)>,
    /// Each stale declaration, with its package.
    pub stale: Vec<(String, Stale)>,
    /// Each read naming a binary its package has not, with its package.
    #[serde(default)]
    pub stale_reads: Vec<(String, Read)>,
    /// What each declared test was not run for, by need: how many tests.
    pub not_run: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Totals {
    pub packages: u64,
    pub runs: u64,
    pub tests: u64,
    pub passed: u64,
    pub failed: u64,
    pub ignored: u64,
    pub not_run: u64,
    pub unfinished: u64,
    pub said_skipped: u64,
    pub unsound_runs: u64,
    pub stale: u64,
}

impl Judgement {
    pub fn fails(&self) -> bool {
        !self.failing.is_empty()
            || !self.unsound.is_empty()
            || !self.stale.is_empty()
            || !self.stale_reads.is_empty()
    }
}

/// Every package's results judged, in the order of their packages, whatever order they come in.
pub fn judge(packages: &[Results]) -> Judgement {
    let mut ordered: Vec<&Results> = packages.iter().collect();
    ordered.sort_by(|a, b| a.package.cmp(&b.package));
    let mut j = Judgement::default();
    for p in ordered {
        let t = &mut j.totals;
        t.packages += 1;
        t.runs += p.runs.len() as u64;
        for test in &p.tests {
            t.tests += 1;
            match test.outcome {
                Outcome::Passed => t.passed += 1,
                Outcome::Failed => t.failed += 1,
                Outcome::Ignored => t.ignored += 1,
                Outcome::NotRun => t.not_run += 1,
                Outcome::Unfinished => t.unfinished += 1,
                Outcome::SaidSkipped => t.said_skipped += 1,
            }
            if test.outcome.fails() {
                j.failing.push((p.package.clone(), test.clone()));
            }
            if let Some(n) = &test.need {
                *j.not_run.entry(n.to_string()).or_default() += 1;
            }
        }
        for r in p.runs.iter().filter(|r| !r.sound) {
            j.totals.unsound_runs += 1;
            j.unsound.push((p.package.clone(), r.clone()));
        }
        for s in &p.stale {
            j.totals.stale += 1;
            j.stale.push((p.package.clone(), s.clone()));
        }
        for r in &p.stale_reads {
            j.totals.stale += 1;
            j.stale_reads.push((p.package.clone(), r.clone()));
        }
    }
    j
}

fn indented(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    for l in text.lines() {
        writeln!(f, "      {l}")?;
    }
    Ok(())
}

/// What people read of a judgement: each failing test, with what it printed; each run that did not end; each stale
/// declaration; what was not run, by need; and the totals.
impl fmt::Display for Judgement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (package, t) in &self.failing {
            let why = match t.outcome {
                Outcome::Failed => "failed".to_string(),
                Outcome::Unfinished => "never finished".to_string(),
                Outcome::SaidSkipped => format!(
                    "said it skipped ({}) and is declared to need nothing",
                    t.output
                        .as_deref()
                        .and_then(said_skipped)
                        .unwrap_or_default()
                ),
                _ => continue,
            };
            writeln!(f, "  {package} {} {}: {why}", t.target, t.name)?;
            if let Some(o) = &t.output {
                indented(f, o)?;
            }
        }
        for (package, r) in &self.unsound {
            writeln!(
                f,
                "  {package} {}: the run did not end as its harness ends one (exit {})",
                r.target, r.status
            )?;
            if let Some(o) = &r.output {
                indented(f, o)?;
            }
        }
        for (package, s) in &self.stale {
            let d = &s.declaration;
            match &s.prefix {
                None => writeln!(
                    f,
                    "  {package}: declared to need {} for {}, which is no test binary of the package",
                    d.need, d.target
                )?,
                Some(p) => writeln!(
                    f,
                    "  {package}: declared to need {} for {} {p}, which names no test",
                    d.need, d.target
                )?,
            }
        }
        for (package, r) in &self.stale_reads {
            writeln!(
                f,
                "  {package}: declared to read {} for {}, which is no test binary of the package",
                r.paths.join(", "),
                r.target
            )?;
        }
        for (need, n) in &self.not_run {
            writeln!(f, "not run, needing {need}: {n} test(s)")?;
        }
        let t = &self.totals;
        writeln!(
            f,
            "tests: {} in {} run(s) of {} package(s): {} passed, {} failed, {} ignored, {} not run, {} unfinished, \
             {} said they skipped; {} run(s) did not end, {} stale declaration(s)",
            t.tests,
            t.runs,
            t.packages,
            t.passed,
            t.failed,
            t.ignored,
            t.not_run,
            t.unfinished,
            t.said_skipped,
            t.unsound_runs,
            t.stale
        )
    }
}

/// One run as the build gives it: its target, its harness, and the run's derivation (`out`), which holds `events.jsonl`
/// and `list` (libtest's), `status` and `output`.
#[derive(Debug, Clone, Deserialize)]
pub struct RunInput {
    pub target: Target,
    pub harness: Harness,
    pub out: String,
}

/// What the build gives `polar-build-plan tests`: the package, its runs, its declarations, and its reads.
#[derive(Debug, Clone, Deserialize)]
pub struct Input {
    pub package: String,
    pub runs: Vec<RunInput>,
    #[serde(default)]
    pub declared: Vec<Declaration>,
    #[serde(default)]
    pub reads: Vec<Read>,
}

/// A run's kept output, read from its derivation: a file it did not write is empty, but its exit status must be there.
pub fn read_run(r: &RunInput) -> anyhow::Result<Ran> {
    use anyhow::Context;
    let file = |name: &str| -> String {
        std::fs::read_to_string(format!("{}/{name}", r.out)).unwrap_or_default()
    };
    let status: i32 = std::fs::read_to_string(format!("{}/status", r.out))
        .with_context(|| format!("{}/status", r.out))?
        .trim()
        .parse()
        .with_context(|| format!("{}/status is no exit status", r.out))?;
    Ok(Ran {
        target: r.target.clone(),
        harness: r.harness,
        status,
        events: file("events.jsonl"),
        list: file("list"),
        output: file("output"),
    })
}

/// A package's results from what the build gives (`Input`), reading each run's derivation.
pub fn tested(input: &Input) -> anyhow::Result<Results> {
    let runs = input
        .runs
        .iter()
        .map(read_run)
        .collect::<anyhow::Result<Vec<_>>>()?;
    let mut results = join(&input.package, &runs, &input.declared);
    results.stale_reads = unread(&runs, &input.reads);
    Ok(results)
}

/// A crate's declarations as its `tests.dhall` writes them, in the workspace's type (src/agents/test-needs.dhall): a
/// need is `Service` or `Machine`, a target `Lib`, `Bin` or `Test` as Cargo selects it, each a Dhall union.
mod written {
    use serde::Deserialize;

    #[derive(Deserialize)]
    pub struct Tests {
        pub needs: Vec<Declaration>,
        pub reads: Vec<Read>,
    }

    #[derive(Deserialize)]
    pub struct Read {
        pub target: Target,
        pub paths: Vec<String>,
    }

    #[derive(Deserialize)]
    pub struct Declaration {
        pub need: Need,
        pub target: Target,
        pub within: Vec<String>,
    }

    #[derive(Deserialize)]
    pub enum Need {
        Service(String),
        Machine(String),
    }

    #[derive(Deserialize)]
    pub enum Target {
        Lib,
        Bin(String),
        Test(String),
    }
}

/// The declarations of a crate's `tests.dhall` (`source`, read from the file at `path`, whose imports, the workspace's
/// type among them, are read beside it). Refused when it is not of the type, or a need, a target's name or a prefix is
/// empty or has a space in it: each is a name, matched exactly; or when a read names no directory, or one that is not a
/// relative path of non-empty parts without spaces (each is found from the workspace's root, exactly).
pub fn declarations(path: &std::path::Path) -> anyhow::Result<Declared> {
    let written: written::Tests = serde_dhall::from_file(path)
        .parse()
        .map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
    let name = |kind: &str, n: String| -> anyhow::Result<String> {
        if n.trim().is_empty() || n.contains(char::is_whitespace) {
            anyhow::bail!("{}: {kind} `{n}` is no name", path.display());
        }
        Ok(n)
    };
    let target = |t: written::Target| -> anyhow::Result<Target> {
        Ok(match t {
            written::Target::Lib => Target::Lib,
            written::Target::Bin(n) => Target::Bin(name("a program", n)?),
            written::Target::Test(n) => Target::Test(name("a test target", n)?),
        })
    };
    let directory = |p: String| -> anyhow::Result<String> {
        let p = name("a read's directory", p)?;
        if p.starts_with('/') || p.split('/').any(str::is_empty) {
            anyhow::bail!(
                "{}: a read's directory `{p}` is not named from the workspace's root",
                path.display()
            );
        }
        Ok(p)
    };
    let needs = written
        .needs
        .into_iter()
        .map(|d| {
            Ok(Declaration {
                need: match d.need {
                    written::Need::Service(s) => Need::Service(name("a service", s)?),
                    written::Need::Machine(m) => Need::Machine(name("a machine's need", m)?),
                },
                target: target(d.target)?,
                within: d
                    .within
                    .into_iter()
                    .map(|p| name("a prefix", p))
                    .collect::<anyhow::Result<_>>()?,
            })
        })
        .collect::<anyhow::Result<_>>()?;
    let reads = written
        .reads
        .into_iter()
        .map(|r| {
            let target = target(r.target)?;
            if r.paths.is_empty() {
                anyhow::bail!("{}: a read for {target} names no directory", path.display());
            }
            Ok(Read {
                target,
                paths: r
                    .paths
                    .into_iter()
                    .map(directory)
                    .collect::<anyhow::Result<_>>()?,
            })
        })
        .collect::<anyhow::Result<_>>()?;
    Ok(Declared { needs, reads })
}

#[cfg(test)]
mod tests;
