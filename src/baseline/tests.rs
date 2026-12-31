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
use crate::analysis::{Diagnostic, Findings, Lint, Role, Unused};

fn lint(unit: &str, code: &str, file: &str, line: u64, text: &str) -> Lint {
    Lint {
        unit: unit.into(),
        diagnostic: Diagnostic {
            level: "error".into(),
            code: code.into(),
            message: "m".into(),
            file: file.into(),
            line,
            text: text.into(),
        },
    }
}

fn found(package: &str, lints: Vec<Lint>) -> Findings {
    Findings {
        package: package.into(),
        lints,
        unused: vec![],
        failed: vec![],
        combinations: vec![],
    }
}

fn name(package: &str, rule: &str, place: &str, text: &str) -> Name {
    Name {
        package: package.into(),
        rule: rule.into(),
        place: place.into(),
        text: text.into(),
    }
}

fn entry(n: Name, count: u32, standing: Standing, why: &str) -> Entry {
    Entry {
        package: n.package,
        rule: n.rule,
        place: n.place,
        text: n.text,
        count,
        standing,
        why: why.into(),
    }
}

fn baseline(entries: Vec<Entry>) -> Baseline {
    Baseline {
        version: VERSION,
        entries,
    }
}

const UNWRAP: &str = "clippy::unwrap_used";

#[test]
fn a_finding_is_named_by_its_line_text_not_its_number_and_counted_once_a_place() {
    let f = found(
        "p",
        vec![
            // The same place, said by the library and by its tests' build of it.
            lint("lib", UNWRAP, "src/a.rs", 10, "    let x = y.unwrap();"),
            lint("test", UNWRAP, "src/a.rs", 10, "    let x = y.unwrap();"),
            // Another place with the same text.
            lint("lib", UNWRAP, "src/a.rs", 40, "let x = y.unwrap();"),
        ],
    );
    let said = named(&f);
    assert_eq!(
        said,
        BTreeMap::from([(
            name("p", UNWRAP, "src/a.rs", "let x = y.unwrap();"),
            (2, 10)
        )])
    );
    let unused = Findings {
        unused: vec![Unused {
            kind: Role::Dev,
            name: "hex".into(),
        }],
        ..found("p", vec![])
    };
    assert_eq!(
        named(&unused).into_keys().collect::<Vec<_>>(),
        [name("p", UNUSED, "dev-dependency", "hex")]
    );
}

#[test]
fn a_feature_set_that_does_not_compile_is_named_by_its_features() {
    let f = Findings {
        combinations: vec![crate::analysis::FailedCombination {
            features: "graph,testing".into(),
            errors: vec![],
        }],
        ..found("p", vec![])
    };
    assert_eq!(
        named(&f).into_keys().collect::<Vec<_>>(),
        [name("p", POWERSET, "graph,testing", "")]
    );
}

#[test]
fn what_the_baseline_holds_passes_said_and_counted_and_more_of_it_fails() {
    let n = name("p", UNWRAP, "src/a.rs", "y.unwrap()");
    let m = name("p", "clippy::expect_used", "src/b.rs", "z.expect(\"set\")");
    let b = baseline(vec![
        entry(
            n.clone(),
            2,
            Standing::Owed,
            "present when it was turned on",
        ),
        entry(m.clone(), 3, Standing::Accepted, "an invariant"),
    ]);
    let f = found(
        "p",
        vec![
            lint("lib", UNWRAP, "src/a.rs", 1, "y.unwrap()"),
            lint("lib", UNWRAP, "src/a.rs", 2, "y.unwrap()"),
            lint("lib", UNWRAP, "src/a.rs", 3, "y.unwrap()"),
            lint(
                "lib",
                "clippy::expect_used",
                "src/b.rs",
                9,
                "z.expect(\"set\")",
            ),
        ],
    );
    let j = judge(&[f], &b);
    assert_eq!(j.len(), 1);
    let j = &j[0];
    assert_eq!(
        j.new,
        [New {
            name: n.clone(),
            more: 1,
            line: 1
        }]
    );
    assert_eq!((j.owed, j.accepted), (2, 1));
    assert_eq!(j.fixed, [(m, 2)], "two of the accepted are gone");
    assert!(j.fails());
}

#[test]
fn a_run_that_failed_with_nothing_said_fails_whatever_the_baseline_holds() {
    let f = Findings {
        failed: vec!["u".into()],
        ..found("p", vec![])
    };
    assert!(judge(&[f], &baseline(vec![]))[0].fails());
}

#[test]
fn the_baseline_written_again_drops_what_was_fixed_and_admits_new_findings_only_when_asked() {
    let kept = name("p", UNWRAP, "src/a.rs", "a.unwrap()");
    let gone = name("p", UNWRAP, "src/a.rs", "b.unwrap()");
    let other = name("q", UNWRAP, "src/q.rs", "q.unwrap()");
    let old = baseline(vec![
        entry(kept.clone(), 3, Standing::Accepted, "an invariant"),
        entry(gone.clone(), 1, Standing::Owed, "then"),
        entry(other.clone(), 1, Standing::Owed, "then"),
    ]);
    let f = found(
        "p",
        vec![
            lint("lib", UNWRAP, "src/a.rs", 1, "a.unwrap()"),
            lint("lib", UNWRAP, "src/a.rs", 2, "c.unwrap()"),
        ],
    );
    let plain = rewritten(std::slice::from_ref(&f), &old, None).expect("nothing to raise");
    assert_eq!(
        plain.entries,
        [
            entry(kept.clone(), 1, Standing::Accepted, "an invariant"),
            entry(other.clone(), 1, Standing::Owed, "then"),
        ],
        "the fixed dropped, the accepted lowered to what is found, another package's kept, the new not admitted"
    );
    let admitted =
        rewritten(std::slice::from_ref(&f), &old, Some("turned on")).expect("nothing to raise");
    assert!(admitted.entries.contains(&entry(
        name("p", UNWRAP, "src/a.rs", "c.unwrap()"),
        1,
        Standing::Owed,
        "turned on"
    )));
    let more = found(
        "p",
        vec![
            lint("lib", UNWRAP, "src/a.rs", 1, "a.unwrap()"),
            lint("lib", UNWRAP, "src/a.rs", 2, "a.unwrap()"),
            lint("lib", UNWRAP, "src/a.rs", 3, "a.unwrap()"),
            lint("lib", UNWRAP, "src/a.rs", 4, "a.unwrap()"),
        ],
    );
    let refused =
        rewritten(&[more], &old, Some("turned on")).expect_err("an accepted count is not raised");
    assert!(refused.contains("a.unwrap()"), "{refused}");
}

#[test]
fn a_baseline_reads_back_as_written_and_one_of_another_format_is_refused() {
    let b = baseline(vec![entry(
        name("p", UNWRAP, "src/a.rs", "a.unwrap()"),
        1,
        Standing::Owed,
        "then",
    )]);
    assert_eq!(read(&written(&b)), Ok(b.clone()));
    let other = written(&b).replace("\"version\": 1", "\"version\": 2");
    assert!(read(&other).is_err());
}
