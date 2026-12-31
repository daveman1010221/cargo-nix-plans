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
//! The findings baseline (docs/plans/build-what-changed/findings-baseline.md): what a build's analysis found that is
//! known and left, committed as `src/agents/findings-baseline.json`, each finding either accepted, with why it stays, or
//! owed, to be fixed. A finding is named by its package, its rule, its file and the text of the line it names, never the
//! line's number, so an edit elsewhere does not make it new; equal names are counted. A build is judged against the
//! baseline: a finding it does not hold, or more of one than it allows, fails the build; one it holds is said and
//! counted; an entry found fewer times than it allows is said as fixed. Committing the baseline is the sign-off, as
//! committing the feature lock is (src/lock.rs), and an owed finding has no deadline (the maintainer, 2026-12-01).

use crate::analysis::{Findings, Role};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// The baseline's format; a baseline of another is refused, never read half understood.
pub const VERSION: u32 = 1;

/// The rule an unused dependency is named by.
pub const UNUSED: &str = "unused-dependency";

/// The rule a feature set the package does not compile with is named by; its place is the features.
pub const POWERSET: &str = "feature-powerset";

/// What names a finding, whatever line it is on: its package, its rule (a lint's code, or [`UNUSED`]), where it is (a
/// lint's file; an unused dependency's kind), and what it is (the text of the lint's line, trimmed; the dependency).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Name {
    pub package: String,
    pub rule: String,
    pub place: String,
    pub text: String,
}

/// Whether a finding is accepted, staying for the reason given, or owed, to be fixed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Standing {
    Accepted,
    Owed,
}

/// A finding the baseline holds, and how many of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub package: String,
    pub rule: String,
    pub place: String,
    pub text: String,
    pub count: u32,
    pub standing: Standing,
    pub why: String,
}

impl Entry {
    pub fn name(&self) -> Name {
        Name {
            package: self.package.clone(),
            rule: self.rule.clone(),
            place: self.place.clone(),
            text: self.text.clone(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Baseline {
    pub version: u32,
    pub entries: Vec<Entry>,
}

/// The names of a package's findings, each with how many places it was found at and the first line of them (for people
/// to find it by). A place said by more than one of the package's units (a library and its tests' build of it) counts
/// once.
pub fn named(found: &Findings) -> BTreeMap<Name, (u32, u64)> {
    let mut places: BTreeMap<Name, BTreeSet<u64>> = BTreeMap::new();
    for l in &found.lints {
        let d = &l.diagnostic;
        places
            .entry(Name {
                package: found.package.clone(),
                rule: d.code.clone(),
                place: d.file.clone(),
                text: d.text.trim().to_string(),
            })
            .or_default()
            .insert(d.line);
    }
    let mut named: BTreeMap<Name, (u32, u64)> = places
        .into_iter()
        .map(|(name, lines)| {
            let first = lines.first().copied().unwrap_or(0);
            (name, (lines.len() as u32, first))
        })
        .collect();
    for u in &found.unused {
        let kind = match u.kind {
            Role::Normal => "dependency",
            Role::Dev => "dev-dependency",
            Role::Build => "build-dependency",
        };
        named.insert(
            Name {
                package: found.package.clone(),
                rule: UNUSED.to_string(),
                place: kind.to_string(),
                text: u.name.clone(),
            },
            (1, 0),
        );
    }
    for c in &found.combinations {
        named.insert(
            Name {
                package: found.package.clone(),
                rule: POWERSET.to_string(),
                place: c.features.clone(),
                text: String::new(),
            },
            (1, 0),
        );
    }
    named
}

/// A finding the baseline does not cover: how many more of it were found than it allows, and the first line found at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct New {
    pub name: Name,
    pub more: u32,
    pub line: u64,
}

/// A package judged against the baseline.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Judged {
    pub package: String,
    pub new: Vec<New>,
    pub owed: u32,
    pub accepted: u32,
    /// Entries found fewer times than they allow, and by how many fewer: to be written down.
    pub fixed: Vec<(Name, u32)>,
    /// Units whose run failed with nothing said, which no baseline accepts.
    pub failed: Vec<String>,
}

impl Judged {
    pub fn fails(&self) -> bool {
        !self.new.is_empty() || !self.failed.is_empty()
    }
}

fn allowed(baseline: &Baseline) -> BTreeMap<Name, &Entry> {
    baseline.entries.iter().map(|e| (e.name(), e)).collect()
}

/// Every package of `found` judged against `baseline`, by package; entries of packages not found are not judged.
pub fn judge(found: &[Findings], baseline: &Baseline) -> Vec<Judged> {
    let allowed = allowed(baseline);
    let mut judged: Vec<Judged> = found
        .iter()
        .map(|f| {
            let named = named(f);
            let mut j = Judged {
                package: f.package.clone(),
                failed: f.failed.clone(),
                ..Judged::default()
            };
            for (name, &(count, line)) in &named {
                let entry = allowed.get(name);
                let allows = entry.map_or(0, |e| e.count);
                let held = count.min(allows);
                match entry.map(|e| e.standing) {
                    Some(Standing::Accepted) => j.accepted += held,
                    Some(Standing::Owed) => j.owed += held,
                    None => {}
                }
                if count > allows {
                    j.new.push(New {
                        name: name.clone(),
                        more: count - allows,
                        line,
                    });
                }
            }
            for (name, e) in allowed.iter().filter(|(n, _)| n.package == f.package) {
                let count = named.get(name).map_or(0, |&(c, _)| c);
                if count < e.count {
                    j.fixed.push((name.clone(), e.count - count));
                }
            }
            j.failed.sort();
            j
        })
        .collect();
    judged.sort_by(|a, b| a.package.cmp(&b.package));
    judged
}

/// The baseline written again from what was found: each entry of a package found lowered to how many of it were found,
/// and dropped when none was; entries of packages not found kept; and, with `admit` (the reason they were let in), each
/// finding more often found than allowed admitted as owed. Raising an accepted entry is refused: what is accepted, and
/// why, is a person's to write.
pub fn rewritten(
    found: &[Findings],
    old: &Baseline,
    admit: Option<&str>,
) -> Result<Baseline, String> {
    let judged_packages: BTreeSet<&str> = found.iter().map(|f| f.package.as_str()).collect();
    let mut entries: BTreeMap<Name, Entry> = BTreeMap::new();
    let mut counts: BTreeMap<Name, u32> = BTreeMap::new();
    for f in found {
        counts.extend(named(f).into_iter().map(|(n, (c, _))| (n, c)));
    }
    for e in &old.entries {
        let name = e.name();
        if !judged_packages.contains(name.package.as_str()) {
            entries.insert(name, e.clone());
            continue;
        }
        let count = counts.get(&name).copied().unwrap_or(0).min(e.count);
        if count > 0 {
            entries.insert(name, Entry { count, ..e.clone() });
        }
    }
    if let Some(why) = admit {
        let mut refused = Vec::new();
        for (name, &count) in &counts {
            match entries.get_mut(name) {
                Some(e) if count > e.count && e.standing == Standing::Accepted => {
                    refused.push(format!(
                        "{} {} {}: {} ({} found, {} accepted)",
                        name.package, name.rule, name.place, name.text, count, e.count
                    ))
                }
                Some(e) => e.count = e.count.max(count),
                None => {
                    entries.insert(
                        name.clone(),
                        Entry {
                            package: name.package.clone(),
                            rule: name.rule.clone(),
                            place: name.place.clone(),
                            text: name.text.clone(),
                            count,
                            standing: Standing::Owed,
                            why: why.to_string(),
                        },
                    );
                }
            }
        }
        if !refused.is_empty() {
            return Err(format!(
                "more is found than these accepted entries allow; what is accepted is a person's to write:\n  {}",
                refused.join("\n  ")
            ));
        }
    }
    Ok(Baseline {
        version: VERSION,
        entries: entries.into_values().collect(),
    })
}

/// A baseline as it is committed: JSON, one key a line, entries in order of their names, so a change to it reads as
/// what changed.
pub fn written(baseline: &Baseline) -> String {
    let mut b = baseline.clone();
    b.entries.sort_by_key(|e| e.name());
    let mut text = serde_json::to_string_pretty(&b).expect("a baseline is always JSON");
    text.push('\n');
    text
}

/// A baseline read from what `written` wrote; refused if it is not one, or is of another format.
pub fn read(text: &str) -> Result<Baseline, String> {
    let b: Baseline =
        serde_json::from_str(text).map_err(|e| format!("it is not a findings baseline: {e}"))?;
    if b.version != VERSION {
        return Err(format!(
            "it is a findings baseline of format {}, and this reads {VERSION}",
            b.version
        ));
    }
    Ok(b)
}

/// The totals of a build's judgement, by rule: found and not covered, owed, accepted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Totals {
    pub by_rule: BTreeMap<String, (u32, u32, u32)>,
    pub failed: u32,
}

/// The totals of `judged`, from `found` and `baseline` (owed and accepted are counted by the rule of their entries).
pub fn totals(found: &[Findings], baseline: &Baseline, judged: &[Judged]) -> Totals {
    let allowed = allowed(baseline);
    let mut t = Totals::default();
    for f in found {
        for (name, (count, _)) in named(f) {
            let row = t.by_rule.entry(name.rule.clone()).or_default();
            if let Some(e) = allowed.get(&name) {
                let held = count.min(e.count);
                match e.standing {
                    Standing::Owed => row.1 += held,
                    Standing::Accepted => row.2 += held,
                }
            }
        }
    }
    for j in judged {
        for n in &j.new {
            t.by_rule.entry(n.name.rule.clone()).or_default().0 += n.more;
        }
        t.failed += j.failed.len() as u32;
    }
    t
}

/// What people read of a package's judgement: each new finding, where to find it, and each entry to be written down.
impl fmt::Display for Judged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for n in &self.new {
            let more = if n.more > 1 {
                format!(" ({} more than allowed)", n.more)
            } else {
                String::new()
            };
            if n.name.rule == UNUSED {
                writeln!(
                    f,
                    "{}: new: unused {} `{}`",
                    self.package, n.name.place, n.name.text
                )?;
            } else if n.name.rule == POWERSET {
                writeln!(
                    f,
                    "{}: new: does not compile with the features {}",
                    self.package, n.name.place
                )?;
            } else {
                writeln!(
                    f,
                    "{}: new: {}:{}: [{}] {}{more}",
                    self.package, n.name.place, n.line, n.name.rule, n.name.text
                )?;
            }
        }
        for k in &self.failed {
            writeln!(
                f,
                "{}: the lint run of {k} failed with nothing said",
                self.package
            )?;
        }
        for (name, fewer) in &self.fixed {
            writeln!(
                f,
                "{}: fixed, to write down: {} fewer of [{}] {}: {}",
                self.package, fewer, name.rule, name.place, name.text
            )?;
        }
        Ok(())
    }
}

/// What closes a build's log: each rule's findings, new, owed and accepted, and the whole.
impl fmt::Display for Totals {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (mut n, mut o, mut a) = (0, 0, 0);
        writeln!(f, "findings by rule: new, owed, accepted")?;
        for (rule, (new, owed, accepted)) in &self.by_rule {
            writeln!(f, "  {rule}: {new}, {owed}, {accepted}")?;
            n += new;
            o += owed;
            a += accepted;
        }
        writeln!(
            f,
            "in all: {n} new, {o} owed, {a} accepted; {} run(s) failed with nothing said",
            self.failed
        )
    }
}

#[cfg(test)]
mod tests;
