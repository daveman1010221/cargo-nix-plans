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

//! `polar-build-plan`: records what Cargo would do for a build, and makes it a plan
//! (docs/plans/build-what-changed/crate-derivations.md).
//!
//! One program in four parts, by where it finds itself:
//! - `record -- <cargo command>`: runs Cargo with this program as rustc's wrapper, then makes the plan from what was
//!   recorded;
//! - rustc's wrapper, inside a recording: writes down each call Cargo makes, compiles for real what is for the build
//!   machine (build scripts, proc macros, and what they are built from), and stands in for every other compile;
//! - a build script's stand-in: after a build script is compiled, a copy of this program takes its place and is known
//!   by its own file (`shims/`); it writes down what Cargo gives the script, runs the real one, and hands Cargo what it
//!   printed;
//! - inside a build script's run, a call it makes to rustc itself (autocfg's probes) is passed through, part of the run.

#![allow(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "a command-line tool: what it prints is its output, for the person who runs it"
)]

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use cargo_nix_plans::call::{self, Call};
use cargo_nix_plans::plan;
use cargo_nix_plans::record::{self, Line, OURS};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

/// The recording's directory: its lines, Cargo's environment as it was started, and its build scripts' stand-ins.
const DIR: &str = "CARGO_NIX_PLANS_DIR";
/// Set for a build script's run, so its own calls to rustc pass through.
const IN_SCRIPT: &str = "CARGO_NIX_PLANS_IN_SCRIPT";
/// Compile every crate for real (to check that stand-ins change nothing in what Cargo does).
const COMPILE_ALL: &str = "CARGO_NIX_PLANS_COMPILE_ALL";
/// What a recording shares with the recordings before it in the same target directory: the build machine's compiles and
/// the build scripts' runs, each done once and reused by the commands after, and the build scripts' stand-ins.
const REUSE: &str = "CARGO_NIX_PLANS_REUSE";

#[derive(Parser)]
#[command(
    name = "cargo-nix-plans",
    version,
    about = "Record what Cargo would do for a build, and make it a plan"
)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run a Cargo build through the recorder, and write its plan.
    Record {
        /// The workspace's root (default: the current directory).
        #[arg(long)]
        root: Option<PathBuf>,
        /// Cargo's target directory (default: <root>/target).
        #[arg(long)]
        target_dir: Option<PathBuf>,
        /// Where the plan is written.
        #[arg(long)]
        out: PathBuf,
        /// Where the recording is kept (default: a directory beside the plan).
        #[arg(long)]
        keep: Option<PathBuf>,
        /// Compile every crate for real, not only what is for the build machine.
        #[arg(long)]
        compile_all: bool,
        /// Share, through this directory, what the build machine compiles and what build scripts print with the commands
        /// recorded before and after this one in the same target directory: a package's plans are recorded one after
        /// another, and each is the plan it would be recorded alone (docs/plans/build-what-changed/crate-derivations.md,
        /// "Record once per package").
        #[arg(long)]
        reuse: Option<PathBuf>,
        /// The Cargo command, after `--`.
        #[arg(last = true, required = true)]
        cargo: Vec<String>,
    },
    /// Validate a plan against Cargo's unit graph (exits DIFFERS, 3, when it differs; 1 when it cannot be validated) of the build (`cargo build … --unit-graph -Z unstable-options`): the
    /// same crates, built the same ways, and the same build-script runs. Exits non-zero, naming what differs.
    Validate {
        #[arg(long)]
        plan: PathBuf,
        #[arg(long)]
        unit_graph: PathBuf,
    },
    /// What a change rebuilds and why, from the base's and the head's inventories (build-plan.nix, each program's
    /// `inventory`, as JSON by program). Exits non-zero when a rebuild has no reason;
    /// a split is said, and refused by the feature lock (`check-lock`).
    Guard {
        #[arg(long)]
        base: PathBuf,
        #[arg(long)]
        head: PathBuf,
        /// Write the report as JSON, for the pipeline to keep with the build's record.
        #[arg(long)]
        json: bool,
    },
    /// A package's analysis from its check plan and its units' lint runs (`input`, as the build writes it; src/analysis.rs):
    /// its findings as JSON on standard output, what people read of them on standard error; exits non-zero when anything
    /// was found.
    Analyse { input: PathBuf },
    /// Judge every package's findings (`analysis`, a directory of `<package>/findings.json`, as `.#analysis` is) against
    /// the findings baseline (src/baseline.rs): what people read on standard error, ending in the totals by rule, and the
    /// judgement as JSON on standard output; exits non-zero when anything is new, or a run failed with nothing said.
    Judge {
        #[arg(long)]
        baseline: PathBuf,
        analysis: PathBuf,
    },
    /// A package's tests from its runs (`input`, as the build writes it; src/tested.rs): its results as JSON on standard
    /// output, what people read of them on standard error. Exits 0 whenever they could be joined, whatever they say: the
    /// judgement (`judge-tests`) is what fails.
    Tests { input: PathBuf },
    /// A crate's declared test needs and reads (`file`, its `tests.dhall`, in the workspace's type test-needs.dhall;
    /// src/tested.rs), as JSON on standard output: what the build skips in its test runs and names as not run, and the
    /// directories outside the crate it gives each test binary's run. Exits non-zero, naming what is wrong, when the file
    /// is not of the type.
    Declarations { file: PathBuf },
    /// Judge every package's tests (`tests`, a directory of `<package>/results.json`, as `.#tests` is; src/tested.rs):
    /// what people read on standard error, each failing test with what it printed, ending in the totals, and the
    /// judgement as JSON on standard output; exits non-zero when a test failed, never finished, or said it skipped
    /// undeclared, a run did not end, or a declaration names no test.
    JudgeTests { tests: PathBuf },
    /// Write the findings baseline again from what was found (`analysis`), on standard output: entries found less often
    /// lowered, none found dropped; with `--admit <why>`, each new finding admitted as owed, for that reason.
    Baseline {
        #[arg(long)]
        baseline: PathBuf,
        #[arg(long)]
        admit: Option<String>,
        analysis: PathBuf,
    },
    /// Write the feature lock of a build (`inventory`, its inventory as JSON by program): every set of features each
    /// package is compiled with, to commit beside Cargo.lock (src/lock.rs).
    Lock { inventory: PathBuf },
    /// Check a build (`inventory`) against its committed feature lock: exits non-zero, naming each, when it compiles a
    /// package with a set the lock does not hold.
    CheckLock {
        #[arg(long)]
        lock: PathBuf,
        inventory: PathBuf,
    },
    /// Make a plan from a recording kept by `record --keep`.
    Plan {
        #[arg(long)]
        root: PathBuf,
        #[arg(long)]
        target_dir: PathBuf,
        recording: PathBuf,
    },
}

/// What `validate` exits with when the plan differs from Cargo's unit graph, apart from any error's 1.
const DIFFERS: u8 = 3;

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("cargo-nix-plans: {e:#}");
            ExitCode::FAILURE
        }
    }
}

#[allow(
    clippy::disallowed_methods,
    reason = "a rustc wrapper and a build's recorder are given their inputs by cargo and nix, in their environment"
)]
fn run() -> Result<ExitCode> {
    if let Some(dir) = std::env::var_os(DIR).map(PathBuf::from) {
        if let Some(real) = shimmed(&dir)? {
            return script(&dir, &real);
        }
        let args: Vec<String> = std::env::args().skip(1).collect();
        if args.is_empty() {
            bail!("run as rustc's wrapper with no rustc to run");
        }
        if std::env::var_os(IN_SCRIPT).is_some() {
            return Err(Command::new(&args[0]).args(&args[1..]).exec()).context("running rustc");
        }
        return wrapper(&dir, &args);
    }
    match Cli::parse().command {
        Cmd::Record {
            root,
            target_dir,
            out,
            keep,
            compile_all,
            reuse,
            cargo,
        } => {
            let root = absolute(&root.unwrap_or(std::env::current_dir()?))?;
            let target_dir = target_dir
                .map(|t| absolute(&t))
                .transpose()?
                .unwrap_or_else(|| root.join("target"));
            let keep = keep.unwrap_or_else(|| out.with_extension("recording"));
            let reuse = reuse.map(|r| absolute(&r)).transpose()?;
            record_build(
                &root,
                &target_dir,
                &out,
                &keep,
                compile_all,
                reuse.as_deref(),
                &cargo,
            )
        }
        Cmd::Validate {
            plan: plan_file,
            unit_graph,
        } => {
            let p: plan::Plan =
                serde_json::from_slice(&fs::read(&plan_file)?).context("reading the plan")?;
            let g: cargo_nix_plans::validate::UnitGraph =
                serde_json::from_slice(&fs::read(&unit_graph)?)
                    .context("reading the unit graph")?;
            let d = cargo_nix_plans::validate::validate(&p, &g);
            if d.is_empty() {
                eprintln!(
                    "cargo-nix-plans: the plan is the build Cargo would make ({} units)",
                    p.units.len()
                );
                return Ok(ExitCode::SUCCESS);
            }
            eprintln!(
                "cargo-nix-plans: the plan is not the build Cargo would make of these sources; record it again"
            );
            for x in d.only_cargo.iter().take(20) {
                eprintln!("  Cargo plans, the plan lacks: {x}");
            }
            for x in d.only_plan.iter().take(20) {
                eprintln!("  the plan has, Cargo does not plan: {x}");
            }
            // A code of its own, so a plan that differs is told from a validation that could not be made.
            Ok(ExitCode::from(DIFFERS))
        }
        Cmd::Guard { base, head, json } => {
            let read = |p: &PathBuf| -> Result<cargo_nix_plans::guard::Inventories> {
                serde_json::from_slice(&fs::read(p)?)
                    .with_context(|| format!("reading {}", p.display()))
            };
            let report = cargo_nix_plans::guard::guard(&read(&base)?, &read(&head)?);
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                print!("{report}");
            }
            Ok(if report.fails() {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            })
        }
        Cmd::Analyse { input } => {
            let input: cargo_nix_plans::analysis::Input =
                serde_json::from_slice(&fs::read(&input)?)
                    .with_context(|| format!("reading {}", input.display()))?;
            let found = cargo_nix_plans::analysis::analyse(&input)?;
            println!("{}", serde_json::to_string_pretty(&found)?);
            eprint!("{found}");
            Ok(if found.fails() {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            })
        }
        Cmd::Judge { baseline, analysis } => {
            let base = read_baseline(&baseline)?;
            let found = analysed(&analysis)?;
            let judged = cargo_nix_plans::baseline::judge(&found, &base);
            for j in &judged {
                eprint!("{j}");
            }
            let totals = cargo_nix_plans::baseline::totals(&found, &base, &judged);
            eprint!("{totals}");
            println!(
                "{}",
                serde_json::to_string_pretty(
                    &serde_json::json!({ "judged": judged, "totals": totals })
                )?
            );
            Ok(if judged.iter().any(|j| j.fails()) {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            })
        }
        Cmd::Tests { input } => {
            let input: cargo_nix_plans::tested::Input = serde_json::from_slice(&fs::read(&input)?)
                .with_context(|| format!("reading {}", input.display()))?;
            let results = cargo_nix_plans::tested::tested(&input)?;
            println!("{}", serde_json::to_string_pretty(&results)?);
            eprint!(
                "{}",
                cargo_nix_plans::tested::judge(std::slice::from_ref(&results))
            );
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Declarations { file } => {
            let declared = cargo_nix_plans::tested::declarations(&file)?;
            println!("{}", serde_json::to_string_pretty(&declared)?);
            Ok(ExitCode::SUCCESS)
        }
        Cmd::JudgeTests { tests } => {
            let judgement = cargo_nix_plans::tested::judge(&tested(&tests)?);
            eprint!("{judgement}");
            println!("{}", serde_json::to_string_pretty(&judgement)?);
            Ok(if judgement.fails() {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            })
        }
        Cmd::Baseline {
            baseline,
            admit,
            analysis,
        } => {
            let base = read_baseline(&baseline)?;
            let written = cargo_nix_plans::baseline::rewritten(
                &analysed(&analysis)?,
                &base,
                admit.as_deref(),
            )
            .map_err(|e| anyhow::anyhow!("{e}"))?;
            print!("{}", cargo_nix_plans::baseline::written(&written));
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Lock { inventory } => {
            print!(
                "{}",
                cargo_nix_plans::lock::written(&cargo_nix_plans::lock::lock_of(&inventories(
                    &inventory
                )?))
            );
            Ok(ExitCode::SUCCESS)
        }
        Cmd::CheckLock { lock, inventory } => {
            let text =
                fs::read_to_string(&lock).with_context(|| format!("reading {}", lock.display()))?;
            let lock = cargo_nix_plans::lock::read(&text)
                .map_err(|e| anyhow::anyhow!("{}: {e}", lock.display()))?;
            let check = cargo_nix_plans::lock::check(&lock, &inventories(&inventory)?);
            eprint!("{check}");
            Ok(if check.fails() {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            })
        }
        Cmd::Plan {
            root,
            target_dir,
            recording,
        } => {
            let p = plan::plan(&text(&root), &text(&target_dir), &lines(&recording)?)?;
            println!("{}", serde_json::to_string_pretty(&p)?);
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// A build's inventories, as JSON by program.
fn inventories(p: &Path) -> Result<cargo_nix_plans::guard::Inventories> {
    serde_json::from_slice(&fs::read(p)?).with_context(|| format!("reading {}", p.display()))
}

fn text(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

fn absolute(p: &Path) -> Result<PathBuf> {
    Ok(if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir()?.join(p)
    })
}

fn record_build(
    root: &Path,
    target_dir: &Path,
    out: &Path,
    keep: &Path,
    compile_all: bool,
    reuse: Option<&Path>,
    cargo: &[String],
) -> Result<ExitCode> {
    if keep.exists() {
        fs::remove_dir_all(keep).with_context(|| format!("clearing {}", keep.display()))?;
    }
    fs::create_dir_all(keep.join("lines"))?;
    fs::create_dir_all(keep.join("shims"))?;
    fs::create_dir_all(keep.join("reused"))?;
    let keep = absolute(keep)?;
    if let Some(reuse) = reuse {
        for d in ["compiled", "runs", "shims"] {
            fs::create_dir_all(reuse.join(d))?;
        }
        // Cargo calls rustc again for every unit only where it has no fingerprint of it: each command is then recorded
        // whole, and what an earlier one did for the build machine is reused, not done again.
        forget_fingerprints(target_dir)?;
    }
    let me = std::env::current_exe()?;
    // Cargo's environment as it is started, against which each call's is told apart.
    let mut base: BTreeMap<String, String> = std::env::vars()
        .filter(|(k, _)| !k.starts_with(OURS))
        .collect();
    base.insert("RUSTC_WRAPPER".into(), text(&me));
    base.insert("CARGO_TARGET_DIR".into(), text(target_dir));
    fs::write(keep.join("base.json"), serde_json::to_vec(&base)?)?;
    // What the build machine must really compile: what a build script's run needs, as Cargo's unit graph of the same
    // build says. Without the graph, everything for the build machine is compiled, as it always was.
    if !compile_all {
        match unit_graph(root, target_dir, cargo).map(|g| cargo_nix_plans::needed::of_graph(&g)) {
            Ok(Some(needed)) => fs::write(keep.join(NEEDED), serde_json::to_vec(&needed)?)?,
            Ok(None) => eprintln!(
                "cargo-nix-plans: Cargo's unit graph could not be read; the build machine's every crate is compiled"
            ),
            Err(e) => eprintln!(
                "cargo-nix-plans: no unit graph of the build ({e}); the build machine's every crate is compiled"
            ),
        }
    }
    let mut c = Command::new(&cargo[0]);
    c.args(&cargo[1..])
        .current_dir(root)
        .env("RUSTC_WRAPPER", &me)
        .env("CARGO_TARGET_DIR", target_dir)
        .env(DIR, &keep);
    if let Some(reuse) = reuse {
        c.env(REUSE, reuse);
    }
    if compile_all {
        c.env(COMPILE_ALL, "1");
    }
    let status = c
        .status()
        .with_context(|| format!("running {}", cargo[0]))?;
    if !status.success() {
        bail!(
            "the build failed ({status}); its recording is in {}",
            keep.display()
        );
    }
    let p = plan::plan(&text(root), &text(target_dir), &lines(&keep)?)?;
    fs::write(out, serde_json::to_string_pretty(&p)? + "\n")?;
    eprintln!(
        "cargo-nix-plans: {} units, {} build-script runs, in {}; {} of the build machine's compiles and runs reused",
        p.units.len(),
        p.runs.len(),
        out.display(),
        fs::read_dir(keep.join("reused"))?.count()
    );
    Ok(ExitCode::SUCCESS)
}

/// Where a recording keeps what the build machine must really compile.
const NEEDED: &str = "needed.json";

/// Cargo's unit graph of the build `cargo` runs: the same command, its messages' format aside, asked for the graph.
fn unit_graph(root: &Path, target_dir: &Path, cargo: &[String]) -> Result<Vec<u8>> {
    let mut args: Vec<String> = Vec::new();
    let mut words = cargo[1..].iter();
    while let Some(w) = words.next() {
        if w == "--message-format" {
            words.next();
        } else if !w.starts_with("--message-format=") {
            args.push(w.clone());
        }
    }
    let at = args.iter().position(|a| a == "--").unwrap_or(args.len());
    args.splice(
        at..at,
        ["--unit-graph", "-Z", "unstable-options"].map(String::from),
    );
    let out = Command::new(&cargo[0])
        .args(&args)
        .current_dir(root)
        .env("CARGO_TARGET_DIR", target_dir)
        .output()
        .with_context(|| format!("running {}", cargo[0]))?;
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(out.stdout)
}

/// Whether the build machine's compile `c` (its arguments `args`) is compiled for real: unless the recording's unit graph
/// knows it and no build script's run needs it; every compile is, where the recording has no graph.
#[allow(
    clippy::disallowed_methods,
    reason = "a rustc wrapper and a build's recorder are given their inputs by cargo and nix, in their environment"
)]
fn needed(dir: &Path, c: &call::Compile, args: &[String]) -> bool {
    let Ok(text) = fs::read(dir.join(NEEDED)) else {
        return true;
    };
    let Ok(needed) = serde_json::from_slice::<cargo_nix_plans::needed::Needed>(&text) else {
        return true;
    };
    let package = std::env::var("CARGO_PKG_NAME").unwrap_or_default();
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    !needed.stands_in(&cargo_nix_plans::needed::of_call(
        &package,
        &version,
        &c.crate_name,
        args,
    ))
}

/// Removes every fingerprint of a target directory, so that Cargo treats every unit as not yet built: `.fingerprint` in a
/// profile's directory (a target triple's too), as Cargo laid them out, and `build/<package>/<hash>/fingerprint`, as it
/// lays them out since. Nothing in a build script's `out` directory is looked at.
fn forget_fingerprints(target_dir: &Path) -> Result<()> {
    fn walk(dir: &Path, below: &[String]) -> Result<()> {
        for e in fs::read_dir(dir)? {
            let e = e?;
            if !e.file_type()?.is_dir() {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            let depth = below.len();
            let in_build = below.iter().rev().nth(2).is_some_and(|b| b == "build");
            if (name == ".fingerprint" && depth <= 2) || (name == "fingerprint" && in_build) {
                fs::remove_dir_all(e.path())?;
            } else if name != "out" && depth < 5 {
                let mut next = below.to_vec();
                next.push(name);
                walk(&e.path(), &next)?;
            }
        }
        Ok(())
    }
    if target_dir.exists() {
        walk(target_dir, &[])?;
    }
    Ok(())
}

/// What a call or a run is, for reuse: its words and its environment, Cargo's plumbing aside. Named by its hash, and the
/// whole kept inside, so that a reuse is of exactly the same.
fn reuse_key(parts: &impl serde::Serialize) -> Result<(String, String)> {
    use std::hash::{Hash, Hasher};
    let text = serde_json::to_string(parts)?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    Ok((format!("{:016x}", h.finish()), text))
}

fn without_plumbing(env: BTreeMap<String, String>) -> BTreeMap<String, String> {
    env.into_iter()
        .filter(|(k, _)| !plan::PLUMBING.contains(&k.as_str()))
        .collect()
}

/// The marker `dir/<name>` for `key`, if it is there and is of exactly this key.
fn reused(dir: &Path, (name, text): &(String, String)) -> Option<String> {
    let held = fs::read_to_string(dir.join(name)).ok()?;
    let (key, rest) = held.split_once('\n')?;
    (key == text).then(|| rest.to_string())
}

fn mark(dir: &Path, (name, text): &(String, String), rest: &str) -> Result<()> {
    fs::write(dir.join(name), format!("{text}\n{rest}"))?;
    Ok(())
}

/// Says, in the recording, that a compile or a run was reused rather than done again.
fn said_reused(dir: &Path) -> Result<()> {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    fs::write(
        dir.join("reused")
            .join(format!("{}-{nanos}", std::process::id())),
        "",
    )?;
    Ok(())
}

/// Keeps those of `files` that are in `dir` in `kept`, to be put back when the same compile is reused.
fn keep_files(dir: &Path, files: &[String], kept: &Path) -> Result<()> {
    fs::create_dir_all(kept)?;
    for f in files {
        let from = dir.join(f);
        if from.exists() {
            fs::copy(&from, kept.join(f))?;
        }
    }
    Ok(())
}

/// Puts every file kept in `kept` back in `dir`.
fn put_back(kept: &Path, dir: &Path) -> Result<()> {
    fs::create_dir_all(dir)?;
    for e in fs::read_dir(kept)? {
        let e = e?;
        let to = dir.join(e.file_name());
        let _ = fs::remove_file(&to);
        fs::copy(e.path(), &to)?;
    }
    Ok(())
}

/// Copies the tree at `from` to `to`, its links as links.
fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)? {
        let e = e?;
        let (src, dst) = (e.path(), to.join(e.file_name()));
        let kind = e.file_type()?;
        if kind.is_dir() {
            copy_tree(&src, &dst)?;
        } else if kind.is_symlink() {
            let _ = fs::remove_file(&dst);
            std::os::unix::fs::symlink(fs::read_link(&src)?, &dst)?;
        } else {
            let _ = fs::remove_file(&dst);
            fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

/// Where a recording's build scripts' stand-ins are known: shared with the recordings it reuses, or its own.
#[allow(
    clippy::disallowed_methods,
    reason = "a rustc wrapper and a build's recorder are given their inputs by cargo and nix, in their environment"
)]
fn shims(dir: &Path) -> PathBuf {
    std::env::var_os(REUSE)
        .map(|r| PathBuf::from(r).join("shims"))
        .unwrap_or_else(|| dir.join("shims"))
}

/// The recording's lines, in any order (the plan does not depend on it).
fn lines(keep: &Path) -> Result<Vec<Line>> {
    let mut out = Vec::new();
    for e in fs::read_dir(keep.join("lines"))? {
        let path = e?.path();
        let text = fs::read_to_string(&path)?;
        out.push(
            serde_json::from_str(&text).with_context(|| format!("reading {}", path.display()))?,
        );
    }
    Ok(out)
}

fn base(dir: &Path) -> Result<BTreeMap<String, String>> {
    Ok(serde_json::from_slice(&fs::read(dir.join("base.json"))?)?)
}

/// Writes one line of the recording in a file of its own, so that calls Cargo makes at once never share one.
fn write_line(dir: &Path, line: &Line) -> Result<()> {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let path = dir
        .join("lines")
        .join(format!("{}-{nanos}.json", std::process::id()));
    let mut f = fs::File::create_new(&path)?;
    f.write_all(serde_json::to_string(line)?.as_bytes())?;
    Ok(())
}

fn real_dir(dir: &str) -> String {
    fs::canonicalize(dir)
        .map(|p| text(&p))
        .unwrap_or_else(|_| dir.to_string())
}

#[allow(
    clippy::disallowed_methods,
    reason = "a rustc wrapper and a build's recorder are given their inputs by cargo and nix, in their environment"
)]
fn wrapper(dir: &Path, args: &[String]) -> Result<ExitCode> {
    let rustc_args = &args[1..];
    let Call::Compile(c) = call::read(rustc_args)? else {
        return Err(Command::new(&args[0]).args(rustc_args).exec()).context("running rustc");
    };
    let env = record::changed(&base(dir)?, std::env::vars());
    let compiled = std::env::var_os(COMPILE_ALL).is_some()
        || (c.for_the_build_machine() && needed(dir, &c, rustc_args));
    let manifest = env
        .get("CARGO_MANIFEST_DIR")
        .cloned()
        .or_else(|| std::env::var("CARGO_MANIFEST_DIR").ok())
        .unwrap_or_default();
    let cwd = text(&std::env::current_dir()?);
    let reuse = std::env::var_os(REUSE).map(PathBuf::from);
    // The search path Cargo gives rustc for the build machine's libraries is made from the target directory as each command
    // lays it out, and differs between commands for the same compile: what the compile is, is everything else.
    let mut what = without_plumbing(env.clone());
    what.remove("LD_LIBRARY_PATH");
    let key = reuse_key(&(rustc_args, &cwd, what))?;
    write_line(
        dir,
        &Line::Compile {
            args: rustc_args.to_vec(),
            cwd,
            env,
            compiled,
            manifest_dir_real: real_dir(&manifest),
        },
    )?;
    if !compiled {
        for m in record::stand_in(&c)? {
            eprintln!("{m}");
        }
        return Ok(ExitCode::SUCCESS);
    }
    let out_dir = Path::new(&c.out_dir);
    let built = out_dir.join(format!("{}{}", c.crate_name, c.extra_filename));
    let real = PathBuf::from(format!("{}.real", built.display()));
    // What the compile leaves for Cargo: its outputs and, for a build script, the real script beside its stand-in.
    let mut outputs: Vec<String> = c.outputs().into_iter().map(|o| o.file).collect();
    if c.is_build_script() {
        outputs.push(format!("{}{}.real", c.crate_name, c.extra_filename));
    }
    // Compiled already, the same, by a command before this one: its outputs are put back where Cargo looks for them (Cargo
    // clears a unit's directory before it builds it again), and a build script's stand-in is known again by its file.
    if let Some(reuse) = &reuse
        && reused(&reuse.join("compiled"), &key).is_some()
    {
        put_back(
            &reuse.join("compiled").join(format!("{}.files", key.0)),
            out_dir,
        )?;
        if c.is_build_script() {
            let m = fs::metadata(&built)?;
            fs::write(
                shims(dir).join(format!("{}-{}", m.dev(), m.ino())),
                text(&real),
            )?;
        }
        said_reused(dir)?;
        return Ok(ExitCode::SUCCESS);
    }
    let made = |reuse: &Option<PathBuf>| -> Result<()> {
        if let Some(reuse) = reuse {
            keep_files(
                out_dir,
                &outputs,
                &reuse.join("compiled").join(format!("{}.files", key.0)),
            )?;
            mark(&reuse.join("compiled"), &key, "")?;
        }
        Ok(())
    };
    if !c.is_build_script() {
        let status = Command::new(&args[0]).args(rustc_args).status()?;
        if status.success() {
            made(&reuse)?;
        }
        return Ok(exit(status.code()));
    }
    // A build script: rustc's word that it is written is held until its stand-in is in place, since Cargo links the
    // script where it runs it on that word, and would otherwise link the real one.
    let done = Command::new(&args[0])
        .args(rustc_args)
        .stderr(Stdio::piped())
        .output()?;
    if done.status.success() {
        fs::rename(&built, &real)?;
        fs::copy(std::env::current_exe()?, &built)?;
        fs::set_permissions(&built, fs::Permissions::from_mode(0o755))?;
        let m = fs::metadata(&built)?;
        fs::write(
            shims(dir).join(format!("{}-{}", m.dev(), m.ino())),
            text(&real),
        )?;
        made(&reuse)?;
    }
    std::io::stderr().write_all(&done.stderr)?;
    Ok(exit(done.status.code()))
}

/// The real build script this program stands in for, when it is one: known by its own file, however Cargo linked it.
fn shimmed(dir: &Path) -> Result<Option<PathBuf>> {
    let m = fs::metadata(std::env::current_exe()?)?;
    let entry = shims(dir).join(format!("{}-{}", m.dev(), m.ino()));
    Ok(fs::read_to_string(&entry).ok().map(PathBuf::from))
}

#[allow(
    clippy::disallowed_methods,
    reason = "a rustc wrapper and a build's recorder are given their inputs by cargo and nix, in their environment"
)]
fn script(dir: &Path, real: &Path) -> Result<ExitCode> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cwd = text(&std::env::current_dir()?);
    let env = record::changed(&base(dir)?, std::env::vars());
    let manifest = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let reuse = std::env::var_os(REUSE).map(|r| PathBuf::from(r).join("runs"));
    // The search path Cargo gives a script for the build machine's libraries is made from the target directory as each
    // command lays it out, and differs between commands for the same run: what the run is, is everything else.
    let mut what = without_plumbing(env.clone());
    what.remove("LD_LIBRARY_PATH");
    let key = reuse_key(&(text(real), &args, &cwd, what))?;
    // Run already, the same, by a command before this one: what it wrote is in its output directory, and what it printed
    // is said again.
    let held = reuse.as_ref().and_then(|r| reused(r, &key));
    let out_dir = std::env::var_os("OUT_DIR").map(PathBuf::from);
    let snapshot = reuse.as_ref().map(|r| r.join(format!("{}.out", key.0)));
    let (stdout, status, raw) = match held.as_deref().and_then(|h| h.split_once('\n')) {
        Some((status, stdout)) => {
            // What the run wrote, put back: Cargo clears a run's output directory before it runs it again.
            if let (Some(snapshot), Some(out_dir)) = (&snapshot, &out_dir)
                && snapshot.exists()
            {
                copy_tree(snapshot, out_dir)?;
            }
            said_reused(dir)?;
            (
                stdout.to_string(),
                status.parse::<i32>().unwrap_or(-1),
                stdout.as_bytes().to_vec(),
            )
        }
        None => {
            let done = Command::new(real)
                .args(&args)
                .env(IN_SCRIPT, "1")
                .stderr(Stdio::inherit())
                .output()?;
            let stdout = String::from_utf8_lossy(&done.stdout).to_string();
            let status = done.status.code().unwrap_or(-1);
            if let Some(r) = &reuse
                && status == 0
            {
                if let (Some(snapshot), Some(out_dir)) = (&snapshot, &out_dir)
                    && out_dir.exists()
                {
                    copy_tree(out_dir, snapshot)?;
                }
                mark(r, &key, &format!("{status}\n{stdout}"))?;
            }
            (stdout, status, done.stdout)
        }
    };
    std::io::stdout().write_all(&raw)?;
    write_line(
        dir,
        &Line::Run {
            script: text(real),
            args,
            cwd,
            env,
            stdout,
            status,
            manifest_dir_real: real_dir(&manifest),
        },
    )?;
    Ok(exit(Some(status)))
}

fn exit(code: Option<i32>) -> ExitCode {
    ExitCode::from(code.unwrap_or(1).clamp(0, 255) as u8)
}

/// The findings baseline at `path`; none there reads as an empty one.
fn read_baseline(path: &Path) -> Result<cargo_nix_plans::baseline::Baseline> {
    if !path.exists() {
        return Ok(cargo_nix_plans::baseline::Baseline {
            version: cargo_nix_plans::baseline::VERSION,
            entries: vec![],
        });
    }
    let text = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    cargo_nix_plans::baseline::read(&text).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))
}

/// Every package's test results (`dir/<package>/results.json`); a package without them is an error, never a pass.
fn tested(dir: &Path) -> Result<Vec<cargo_nix_plans::tested::Results>> {
    let mut packages: Vec<_> = fs::read_dir(dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .filter_map(|e| e.ok())
        .map(|e| e.path().join("results.json"))
        .collect();
    packages.sort();
    packages
        .iter()
        .map(|p| {
            serde_json::from_slice(
                &fs::read(p).with_context(|| format!("reading {}", p.display()))?,
            )
            .with_context(|| format!("parsing {}", p.display()))
        })
        .collect()
}

/// Every package's findings in an analysis (`dir/<package>/findings.json`), in order of the packages.
fn analysed(dir: &Path) -> Result<Vec<cargo_nix_plans::analysis::Findings>> {
    let mut packages: Vec<_> = fs::read_dir(dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .filter_map(|e| e.ok())
        .map(|e| e.path().join("findings.json"))
        .filter(|p| p.exists())
        .collect();
    packages.sort();
    packages
        .iter()
        .map(|p| {
            serde_json::from_slice(
                &fs::read(p).with_context(|| format!("reading {}", p.display()))?,
            )
            .with_context(|| format!("parsing {}", p.display()))
        })
        .collect()
}
