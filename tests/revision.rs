//! Revisions (ADR R3): the Spec carried from one revision of a part to the next through
//! quiddity's correspondence, the new revision drawn with it, and what changed.

use std::path::{Path, PathBuf};
use std::process::Command;

use draftwright::revision::{Revised, diff};
use serde_json::{Value, json};

fn pair(case: &str) -> (PathBuf, PathBuf) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/revisions");
    (
        dir.join(format!("{case}.old.step.gz")),
        dir.join(format!("{case}.new.step.gz")),
    )
}

fn revised(case: &str, spec: Value) -> Revised {
    let (old, new) = pair(case);
    diff(&old, &new, None, &spec).unwrap_or_else(|e| panic!("{case}: {e:?}"))
}

fn spec(dimensions: Value) -> Value {
    json!({ "schema": "draftwright.spec/3", "sheet": {}, "dimensions": dimensions })
}

fn label(r: &Revised, id: &str) -> String {
    r.new
        .plan()
        .dimensions
        .iter()
        .find(|d| d.id == id)
        .unwrap_or_else(|| panic!("no {id}"))
        .label
        .clone()
}

#[test]
fn removing_a_hole_carries_the_entries_of_the_holes_that_renumber() {
    // Old holes 3 (⌀8 at 85, 15) and 4 (⌀6 at 40, 45) are holes 2 and 3 of the new part.
    let r = revised(
        "hole_removed",
        spec(json!({
            "d:f:hole:f8/bore.diameter": { "tolerance": "+0.1 -0" },
            "d:f:hole:f9/location.length.x": { "tolerance": "±0.05" },
            "d:f:hole:f7/bore.diameter": { "tolerance": "±0.2" },
        })),
    );
    assert_eq!(
        r.report.carried_spec["dimensions"],
        json!({
            "d:f:hole:f7/bore.diameter": { "tolerance": "+0.1 -0" },
            "d:f:hole:f8/location.length.x": { "tolerance": "±0.05" },
        })
    );
    assert!(
        label(&r, "d:f:hole:f7/bore.diameter").starts_with("⌀8 +0.1"),
        "the ⌀8 hole keeps its tolerance"
    );
    assert_eq!(label(&r, "d:f:hole:f8/location.length.x"), "40 ±0.05");
    assert_eq!(
        label(&r, "d:f:hole:f8/bore.diameter"),
        "⌀6 THRU",
        "the ⌀6 hole gains nothing"
    );
    let orphaned: Vec<&str> = r
        .report
        .spec
        .iter()
        .filter(|e| e.class == "orphaned")
        .map(|e| e.path.as_str())
        .collect();
    assert_eq!(
        orphaned,
        ["dimensions/d:f:hole:f7/bore.diameter"],
        "the removed hole's entry is kept aside"
    );
    assert_eq!(r.report.verdict, "decide");
    let gone: Vec<_> = r
        .report
        .features
        .iter()
        .map(|f| (f.class.as_str(), f.old.as_deref()))
        .collect();
    assert_eq!(gone, [("orphaned", Some("f:hole:f7"))]);
    assert_eq!(r.report.edges.added, 0);
    assert!(
        r.report.edges.removed > 0,
        "the removed hole's edges are marked"
    );
}

#[test]
fn a_moved_hole_changes_its_location_and_carries_its_tolerance() {
    let r = revised(
        "hole_moved",
        spec(json!({ "d:f:hole:f8/location.length.x": { "tolerance": "±0.1" } })),
    );
    assert_eq!(r.report.verdict, "ok");
    let changed: Vec<_> = r
        .report
        .annotations
        .iter()
        .map(|a| {
            (
                a.class.as_str(),
                a.new.as_deref(),
                a.from.as_deref(),
                a.to.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        changed,
        [(
            "changed",
            Some("d:f:hole:f8/location.length.x"),
            Some("40 ±0.1"),
            Some("25 ±0.1")
        )]
    );
    assert_eq!(r.report.features.len(), 1);
    assert_eq!(r.report.features[0].class, "adapted");
    assert!(r.report.features[0].changes.contains_key("position"));
    let marked = r.marked();
    let layer = |name: &str| {
        marked
            .layers
            .iter()
            .find(|l| l.name == name)
            .map_or(0, |l| l.items.len())
    };
    assert!(
        layer("revision_added") > 0
            && layer("revision_removed") > 0
            && layer("revision_changed") > 0
    );
    assert!(marked.png(50.0).is_ok());
}

#[test]
fn a_resized_boss_is_one_changed_callout() {
    let r = revised("boss_resized", spec(json!({})));
    let changed: Vec<_> = r
        .report
        .annotations
        .iter()
        .map(|a| (a.from.as_deref(), a.to.as_deref()))
        .collect();
    assert_eq!(changed, [(Some("ø20"), Some("ø26"))]);
    // #226: the larger boss's interior ø26 leader runs up its vertical centre line, which the
    // ø20 leader did not; that new warning is the revision's only problem.
    let added: Vec<_> = r
        .report
        .problems
        .added
        .iter()
        .map(|p| p.code.as_str())
        .collect();
    assert_eq!(added, ["leader_along_centreline"]);
    for problem in &r.report.problems.added {
        assert_eq!(problem.tier, draftwright::finding::Tier::Tidy);
        assert_eq!(serde_json::to_value(problem).unwrap()["tier"], "tidy");
    }
    assert!(r.report.problems.resolved.is_empty());
    assert_eq!(r.report.verdict, "problems");
}

/// The two ⌀7 holes of `symmetric_holes.py`'s plate, one at each end: a half turn about the
/// plate's centre takes each onto the other.
fn twins_asked(r: &Revised) {
    // quiddity broke the tie (none of its own entries is ambiguous): draftwright asks.
    assert!(
        r.correspondence
            .features
            .iter()
            .all(|e| e.class != quiddity::correspondence::Class::Ambiguous)
    );
    let holes: Vec<_> = r
        .report
        .features
        .iter()
        .filter(|f| f.kind == "hole")
        .collect();
    assert_eq!(holes.len(), 2, "{:?}", r.report.features);
    for f in holes {
        assert_eq!(f.class, "ambiguous", "{f:?}");
        assert_eq!(f.candidates.len(), 2, "{f:?}");
    }
    assert_eq!(r.report.verdict, "decide");
    assert!(r.report.question.is_none(), "each tie is asked by itself");
    assert!(
        r.markdown("plate", None)
            .contains("can't tell which it is now")
    );
}

#[test]
fn symmetric_repeats_are_asked_not_guessed() {
    // The plate changed (6 → 9 thick) and is symmetric: the half turn fits it as well as the
    // identity, so which hole is which is a tie, told from quiddity's other motions.
    let r = revised("symmetric_thickened", spec(json!({})));
    assert!(r.correspondence.alignment.symmetric);
    twins_asked(&r);
}

#[test]
fn a_symmetric_part_saved_turned_asks_which_twin_is_which() {
    // Unchanged but saved turned a half turn: quiddity's face map under each alternative says
    // which entries the alternatives map elsewhere.
    let r = revised("symmetric_turned", spec(json!({})));
    assert_eq!(
        r.correspondence.verdict,
        quiddity::correspondence::Verdict::Symmetric
    );
    twins_asked(&r);
}

#[test]
fn a_tie_is_asked_of_every_twin() {
    // One hole moved (x = 65 → 70): the identity keeps the other hole, the half turn keeps
    // none better, so the twins are a tie. The unmoved hole is asked too, not carried to the
    // new hole that is also its moved twin's candidate.
    let r = revised("symmetric_hole_moved", spec(json!({})));
    assert!(r.correspondence.alignment.symmetric);
    // quiddity carried the unmoved hole and asked nothing: only closing the tie asks it.
    let holes = |class| {
        r.correspondence
            .features
            .iter()
            .filter(|e| e.class == class && e.old.starts_with("holes/"))
            .count()
    };
    assert_eq!(holes(quiddity::correspondence::Class::Carried), 1);
    assert_eq!(holes(quiddity::correspondence::Class::Ambiguous), 0);
    let holes: Vec<_> = r
        .report
        .features
        .iter()
        .filter(|f| f.kind == "hole" && f.old.is_some())
        .collect();
    assert_eq!(holes.len(), 2, "{:?}", r.report.features);
    for f in &holes {
        assert_eq!(f.class, "ambiguous", "{f:?}");
    }
    // Each one's candidates include the other's.
    for f in &holes {
        for g in &holes {
            for c in &g.candidates {
                assert!(f.candidates.contains(c), "{f:?} lacks {c} of {g:?}");
            }
        }
    }
    // No new hole is carried as a match while it is another entry's candidate.
    let candidates: Vec<&String> = r
        .report
        .features
        .iter()
        .flat_map(|f| &f.candidates)
        .collect();
    for f in &r.report.features {
        if f.class == "adapted"
            && let Some(n) = &f.new
        {
            assert!(!candidates.contains(&n), "{n} carried and asked");
        }
    }
    assert_eq!(r.report.verdict, "decide");
}

#[test]
fn a_thickened_plate_carries_its_holes_deepened() {
    // quiddity#427 aligns plate_thickened at the identity, and the plate is not symmetric (its
    // holes are not placed symmetrically), so nothing is a tie: each hole is adapted, only
    // deeper.
    let r = revised("plate_thickened", spec(json!({})));
    assert!(!r.correspondence.alignment.symmetric);
    let holes: Vec<_> = r
        .report
        .features
        .iter()
        .filter(|f| f.kind == "hole")
        .collect();
    assert!(!holes.is_empty());
    for f in holes {
        assert_eq!(f.class, "adapted", "{f:?}");
        assert_eq!(f.new, f.old);
        let depth = &f.changes["sizes.depth"];
        assert!((depth.old.as_f64().unwrap() - 10.).abs() < 1e-6, "{f:?}");
        assert!((depth.new.as_f64().unwrap() - 12.).abs() < 1e-6, "{f:?}");
    }
    assert_eq!(r.report.verdict, "ok");
}

#[test]
fn a_turned_part_carries_everything_and_says_so() {
    let r = revised(
        "whole_part_moved",
        spec(json!({ "d:f:hole:f8/location.length.x": { "tolerance": "±0.1" } })),
    );
    assert!(r.report.alignment.found);
    assert!(r.report.features.is_empty(), "every feature carried");
    assert!(r.report.spec.is_empty(), "every entry carried unchanged");
    assert!(r.report.summary.contains("turned"));
    assert_eq!(
        r.report.edges.added + r.report.edges.removed,
        0,
        "a turned part's edges are not compared"
    );
}

#[test]
fn the_same_file_has_nothing_to_report() {
    let (old, _) = pair("hole_moved");
    let r = diff(
        &old,
        &old,
        None,
        &spec(json!({ "d:f:hole:f8/location.length.x": { "tolerance": "±0.1" } })),
    )
    .unwrap();
    assert_eq!(r.report.verdict, "ok");
    assert!(
        r.report.features.is_empty() && r.report.annotations.is_empty() && r.report.spec.is_empty()
    );
    assert_eq!(r.report.edges.added + r.report.edges.removed, 0);
}

#[test]
fn the_command_line_writes_the_report_and_the_marked_drawing() {
    let (old, new) = pair("hole_removed");
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("revision_cli");
    let spec_path = dir.with_extension("spec.json");
    std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
    std::fs::write(
        &spec_path,
        spec(json!({ "d:f:hole:f7/bore.diameter": { "tolerance": "±0.2" } })).to_string(),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_draftwright"))
        .args([
            "diff",
            old.to_str().unwrap(),
            new.to_str().unwrap(),
            "--spec",
            spec_path.to_str().unwrap(),
            "-o",
            dir.to_str().unwrap(),
            "--title",
            "Plate",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let printed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(printed["verdict"], "decide");
    for file in [
        "report.json",
        "report.md",
        "spec.json",
        "changes.svg",
        "changes.png",
        "drawing.svg",
    ] {
        assert!(dir.join(file).is_file(), "{file}");
    }
    let md = std::fs::read_to_string(dir.join("report.md")).unwrap();
    assert!(md.starts_with("### Plate\n\n⚠️"), "{md}");
    assert!(
        md.contains("`dimensions/d:f:hole:f7/bore.diameter` (orphaned)"),
        "{md}"
    );
    assert!(md.contains("![What changed"), "{md}");
}

#[test]
fn an_unapplied_edit_on_both_revisions_does_not_ask_for_a_new_decision() {
    let (old, _) = pair("hole_moved");
    let r = diff(
        &old,
        &old,
        None,
        &spec(json!({ "d:f:hole:99/bore.diameter": { "tolerance": "±0.1" } })),
    )
    .unwrap();
    let classes: Vec<_> = r.report.spec.iter().map(|e| e.class.as_str()).collect();
    assert!(classes.is_empty());
    assert_eq!(r.report.verdict, "ok", "{}", r.report.summary);
    assert!(
        r.new
            .plan()
            .problems
            .iter()
            .any(|p| p.code == "dimension_edit_unapplied")
    );
    assert_eq!(
        r.report.carried_spec["dimensions"]["d:f:hole:99/bore.diameter"],
        json!({"tolerance":"±0.1"})
    );
    assert!(r.new.plan().dimensions.iter().any(|d| d.placed.is_some()));
}

/// FTC-08's floor rounds are four fillets on one quiddity record (a pocket quiddity 0.5.0 reports
/// in place of a slot and its rounds, read back as both by the bridge). A Spec entry on each
/// carries through a revision to the same round, rather than all four reaching the first.
#[test]
fn spec_entries_on_a_pockets_floor_rounds_each_carry_to_their_own_round() {
    let Some(corpus) = std::env::var_os("DRAFTWRIGHT_CORPUS")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join("repos/quiddity/tests/corpus"))
        })
        .filter(|d| d.is_dir())
    else {
        eprintln!("SKIPPED: the corpus is not found; set DRAFTWRIGHT_CORPUS");
        return;
    };
    let part = corpus.join("nist/nist_ftc_08_asme1_rc.stp");
    let features: serde_json::Map<String, Value> = ["f84", "f85", "f135", "f82"]
        .iter()
        .map(|f| (format!("f:fillet:{f}"), json!({ "note": "BREAK ALL" })))
        .collect();
    let spec = json!({ "schema": "draftwright.spec/3", "sheet": {}, "features": features });
    let r = diff(&part, &part, None, &spec).unwrap();
    let listed: Vec<_> = r
        .report
        .spec
        .iter()
        .map(|e| (e.path.as_str(), e.class.as_str()))
        .collect();
    assert!(listed.is_empty(), "{listed:?}");
}
