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

//! Properties of the findings baseline (src/baseline.rs; AGENTS.md, "Testing"): a finding is new exactly by how many more
//! of it were found than the baseline allows; the judgement does not depend on the order of anything, nor on the line
//! numbers findings are at; and a baseline written again from what was found, admitting what is new, passes it.

use cargo_nix_plans::analysis::{Diagnostic, Findings, Lint};
use cargo_nix_plans::baseline::{Baseline, Entry, Standing, VERSION, judge, named, rewritten};
use proptest::prelude::*;

fn lints() -> impl Strategy<Value = Vec<Lint>> {
    proptest::collection::vec(("[uv]", "[ab]", "[fg]", 1u64..6, "[xy]"), 0..12).prop_map(|ls| {
        ls.into_iter()
            .map(|(unit, code, file, line, text)| Lint {
                unit,
                diagnostic: Diagnostic {
                    level: "error".into(),
                    code,
                    message: "m".into(),
                    file,
                    line,
                    text,
                },
            })
            .collect()
    })
}

fn found() -> impl Strategy<Value = Vec<Findings>> {
    (lints(), lints()).prop_map(|(p, q)| {
        vec![
            Findings {
                package: "p".into(),
                lints: p,
                unused: vec![],
                failed: vec![],
                combinations: vec![],
            },
            Findings {
                package: "q".into(),
                lints: q,
                unused: vec![],
                failed: vec![],
                combinations: vec![],
            },
        ]
    })
}

fn old() -> impl Strategy<Value = Baseline> {
    proptest::collection::vec(
        ("[pq]", "[ab]", "[fg]", "[xy]", 1u32..4, any::<bool>()),
        0..8,
    )
    .prop_map(|es| {
        let mut entries: Vec<Entry> = es
            .into_iter()
            .map(|(package, rule, place, text, count, accepted)| Entry {
                package,
                rule,
                place,
                text,
                count,
                standing: if accepted {
                    Standing::Accepted
                } else {
                    Standing::Owed
                },
                why: "w".into(),
            })
            .collect();
        entries.sort_by_key(|a| a.name());
        entries.dedup_by(|a, b| a.name() == b.name());
        Baseline {
            version: VERSION,
            entries,
        }
    })
}

proptest! {
    #[test]
    fn a_finding_is_new_by_exactly_how_many_more_were_found_than_allowed(found in found(), old in old()) {
        for j in judge(&found, &old) {
            let f = found.iter().find(|f| f.package == j.package).unwrap();
            for (name, (count, _)) in named(f) {
                let allowed = old.entries.iter().find(|e| e.name() == name).map_or(0, |e| e.count);
                let more = j.new.iter().find(|n| n.name == name).map_or(0, |n| n.more);
                prop_assert_eq!(more, count.saturating_sub(allowed), "{:?}", name);
            }
        }
    }

    #[test]
    fn the_judgement_does_not_depend_on_order_or_on_line_numbers(found in found(), old in old(), shift in 1u64..50) {
        let mut reordered = found.clone();
        reordered.reverse();
        for f in &mut reordered { f.lints.reverse(); }
        let mut entries = old.clone();
        entries.entries.reverse();
        let mut moved = found.clone();
        for f in &mut moved { for l in &mut f.lints { l.diagnostic.line += shift; } }
        let strip = |js: Vec<cargo_nix_plans::baseline::Judged>| js.into_iter().map(|mut j| {
            for n in &mut j.new { n.line = 0; }
            j
        }).collect::<Vec<_>>();
        let first = strip(judge(&found, &old));
        prop_assert_eq!(&first, &strip(judge(&reordered, &entries)));
        prop_assert_eq!(&first, &strip(judge(&moved, &old)));
    }

    #[test]
    fn a_baseline_written_again_admitting_what_is_new_passes_what_was_found(found in found(), old in old()) {
        if let Ok(written) = rewritten(&found, &old, Some("admitted")) {
            prop_assert!(judge(&found, &written).iter().all(|j| j.new.is_empty()));
        }
    }
}
