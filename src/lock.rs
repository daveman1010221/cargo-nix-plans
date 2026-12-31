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

//! The feature lock (docs/plans/build-what-changed/crate-derivations.md, "Guard"; the maintainer, 2026-11-30: "Committed
//! feature lock"): every set of features each package is compiled with, for the target and for the build machine apart,
//! across every program a build makes, as `polar-build-plan lock` writes it from the build's inventory, committed beside
//! Cargo.lock. A build that compiles a package with a set its lock does not hold is refused until the lock is written
//! again and committed: that commit is the sign-off for a new set, and nothing of it depends on which build came before.
//! A set the lock holds and no program compiles any more is said and not refused, as a build can only narrow by it.

use crate::guard::Inventories;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// The lock's format; a lock of another is refused, never read half understood.
pub const VERSION: u32 = 1;

/// Each package's sets of features, by `name@version`, for the target and for the build machine.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lock {
    pub version: u32,
    pub target: BTreeMap<String, BTreeSet<Vec<String>>>,
    pub host: BTreeMap<String, BTreeSet<Vec<String>>>,
}

/// A set of features a build compiles a package with and its lock does not hold, and the programs that compile it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Unlocked {
    pub package: String,
    pub host: bool,
    pub features: Vec<String>,
    pub programs: Vec<String>,
}

/// A build checked against its lock: the sets it lacks, which refuse the build, and the sets it holds that no program
/// compiles any more (package, for the build machine, features), which do not.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Check {
    pub unlocked: Vec<Unlocked>,
    pub unused: Vec<(String, bool, Vec<String>)>,
}

impl Check {
    pub fn fails(&self) -> bool {
        !self.unlocked.is_empty()
    }
}

/// Every set each package is compiled with, by side, with the programs that compile it: build scripts' own units
/// aside, which carry no features of their package's; each set in order, as Cargo's order of them means nothing.
fn compiled(build: &Inventories) -> BTreeMap<(String, bool, Vec<String>), BTreeSet<String>> {
    let mut sets: BTreeMap<(String, bool, Vec<String>), BTreeSet<String>> = BTreeMap::new();
    for (program, inventory) in build {
        for u in inventory
            .units
            .values()
            .filter(|u| !u.crate_name.starts_with("build_script_"))
        {
            let mut features = u.features.clone();
            features.sort();
            features.dedup();
            sets.entry((u.package.clone(), u.host, features))
                .or_default()
                .insert(program.clone());
        }
    }
    sets
}

/// The lock of a build: every set each of its packages is compiled with.
pub fn lock_of(build: &Inventories) -> Lock {
    let mut lock = Lock {
        version: VERSION,
        ..Lock::default()
    };
    for (package, host, features) in compiled(build).into_keys() {
        let side = if host {
            &mut lock.host
        } else {
            &mut lock.target
        };
        side.entry(package).or_default().insert(features);
    }
    lock
}

/// A build checked against `lock`.
pub fn check(lock: &Lock, build: &Inventories) -> Check {
    let held = |package: &str, host: bool, features: &Vec<String>| {
        let side = if host { &lock.host } else { &lock.target };
        side.get(package)
            .is_some_and(|sets| sets.contains(features))
    };
    let compiled = compiled(build);
    let unlocked = compiled
        .iter()
        .filter(|((package, host, features), _)| !held(package, *host, features))
        .map(|((package, host, features), programs)| Unlocked {
            package: package.clone(),
            host: *host,
            features: features.clone(),
            programs: programs.iter().cloned().collect(),
        })
        .collect();
    let unused = [(&lock.target, false), (&lock.host, true)]
        .into_iter()
        .flat_map(|(side, host)| {
            side.iter().flat_map(move |(package, sets)| {
                sets.iter()
                    .map(move |features| (package.clone(), host, features.clone()))
            })
        })
        .filter(|key| !compiled.contains_key(key))
        .collect();
    Check { unlocked, unused }
}

/// A lock as it is committed: JSON, one key a line, in order, so a change to it reads as what changed.
pub fn written(lock: &Lock) -> String {
    let mut text = serde_json::to_string_pretty(lock).expect("a lock is always JSON");
    text.push('\n');
    text
}

/// A lock read from what `written` wrote; refused if it is not one, or is of another format.
pub fn read(text: &str) -> Result<Lock, String> {
    let lock: Lock =
        serde_json::from_str(text).map_err(|e| format!("it is not a feature lock: {e}"))?;
    if lock.version != VERSION {
        return Err(format!(
            "it is a feature lock of format {}, and this reads {VERSION}",
            lock.version
        ));
    }
    Ok(lock)
}

/// What a check says to people: each set refused, with its programs, and how to sign it off; and what the lock holds
/// that nothing compiles any more.
impl fmt::Display for Check {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let side = |host: bool| {
            if host {
                "for the build machine"
            } else {
                "for the target"
            }
        };
        for u in &self.unlocked {
            writeln!(
                f,
                "  {} {} with {:?}, which the feature lock does not hold [{}]",
                u.package,
                side(u.host),
                u.features,
                u.programs.join(", ")
            )?;
        }
        for (package, host, features) in &self.unused {
            writeln!(
                f,
                "  {package} {} with {features:?} is in the feature lock and compiled by no program",
                side(*host)
            )?;
        }
        if self.fails() {
            writeln!(
                f,
                "the feature lock refuses this build: {} set(s) of features it does not hold; if they are meant, write \
                 the lock again (nix build .#featureLock, then copy the result to src/agents/feature-sets.lock) and \
                 commit it",
                self.unlocked.len()
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
