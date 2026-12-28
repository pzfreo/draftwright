//! Render never panics: parts whose drawing once stopped the port with a panic, analysed,
//! planned and rendered whole, as the command line does.

use draftwright::api::{self, Features};
use draftwright::model::Spec;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The AP242 fixture *name* (`tests/fixtures/pmi/step/<name>.gz`), unzipped to a STEP file.
fn fixture(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pmi/step");
    let mut step = Vec::new();
    flate2::read::GzDecoder::new(std::fs::File::open(root.join(format!("{name}.gz"))).unwrap())
        .read_to_end(&mut step)
        .unwrap();
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&path, step).unwrap();
    path
}

/// nist_stc_10's top view has closed periodic cubics (where the cross holes meet the ø7 holes)
/// whose stretches haecceity unwraps into the curve's second period, past its knots:
/// `output::bezier_pieces` took the span index past the poles and the render panicked ("range
/// end index 28 out of range for slice of length 25"). Each stretch is now wrapped into the
/// domain and drawn, so the part renders in every format with no edge left out.
/// Native DXF is an accepted format and embeds the same resumable Spec.
#[test]
fn dxf_export_is_editable() {
    let (_, files) = api::render_from(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/parts/plate.step"),
        Features::Native,
        &Spec::default(),
        &["dxf"],
        api::DPI,
    )
    .unwrap();
    assert_eq!(files.len(), 1);
    let d = dxf::Drawing::load(&mut std::io::Cursor::new(&files[0].1)).unwrap();
    assert!(
        d.entities()
            .any(|e| matches!(e.specific, dxf::entities::EntityType::RotatedDimension(_)))
    );
    assert!(d.blocks().any(|b| b.name == "TITLE_BLOCK"));
}

#[test]
fn nist_stc_10_renders() {
    let step = fixture("nist_stc_10_asme1_ap242-e2.stp");
    let (plan, files) = api::render_from(
        &step,
        Features::Native,
        &Spec::default(),
        &["svg", "pdf", "png"],
        api::DPI,
    )
    .unwrap();
    let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names.len(), 3, "{names:?}");
    assert!(files.iter().all(|(_, bytes)| !bytes.is_empty()));
    let undrawn: Vec<&str> = plan
        .problems
        .iter()
        .filter(|p| p.code == "edges_not_drawn")
        .map(|p| p.message.as_str())
        .collect();
    assert!(undrawn.is_empty(), "{undrawn:?}");
}

/// draftwright#670: the front view shows the smaller disc's rim only hidden, and the round end
/// hides the disc from the side. Its diameter was given to the side view, where no leader can end
/// on a visible edge, and the render stopped with an index error. The plan view shows the disc and
/// carries it. Without a plan view it is drawn at its hidden rim, and the drawing says so.
#[test]
fn a_disc_hidden_from_the_side_is_dimensioned_where_it_shows() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/parts");
    let size = |plan: &draftwright::model::Plan, label: &str| {
        let d = plan.dimensions.iter().find(|d| d.label == label);
        d.filter(|d| d.placed.is_some()).map(|d| d.view.clone())
    };
    let hidden = |plan: &draftwright::model::Plan| {
        plan.problems
            .iter()
            .filter(|p| p.code == "leader_to_hidden_edge" && p.message.contains('ø'))
            .count()
    };
    for (name, labels) in [
        ("discs-behind-round-end", ["ø72", "ø80"]),
        ("discs-behind-round-end-small", ["ø60", "ø68"]),
        ("discs-behind-round-end-large", ["ø88", "ø100"]),
    ] {
        let step = root.join(format!("{name}.step.gz"));
        let (plan, files) = api::render_from(
            &step,
            Features::Native,
            &Spec::default(),
            &["svg"],
            api::DPI,
        )
        .unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(size(&plan, labels[0]).as_deref(), Some("v:plan"), "{name}");
        assert_eq!(size(&plan, labels[1]).as_deref(), Some("v:front"), "{name}");
        assert_eq!(hidden(&plan), 0, "{name}: {:?}", plan.problems);
    }
    let spec: Spec =
        serde_json::from_value(serde_json::json!({"views": {"plan": {"omit": true}}})).unwrap();
    let step = root.join("discs-behind-round-end.step.gz");
    let (_, a) = draftwright::model::analyse_native(&step).unwrap();
    let plan = draftwright::model::plan(&a, &spec).unwrap();
    assert_eq!(size(&plan, "ø72").as_deref(), Some("v:front"));
    assert_eq!(hidden(&plan), 1, "{:?}", plan.problems);
    // A Spec may still name the side view. No leader is possible there: the diameter is reported
    // by name, the rest is drawn, and the offered fix puts it back in the plan view.
    let id = &(plan.dimensions.iter().find(|d| d.label == "ø72"))
        .unwrap()
        .id;
    for entry in [
        serde_json::json!({"view": "side"}),
        serde_json::json!({"place": {"view": "side"}}),
        serde_json::json!({"view": "side", "place": {"view": "side"}}),
        serde_json::json!({"view": "plan", "place": {"view": "side"}}),
    ] {
        let spec: Spec =
            serde_json::from_value(serde_json::json!({"dimensions": {id: entry}})).unwrap();
        let plan = draftwright::model::plan(&a, &spec).unwrap();
        let undrawn: Vec<_> = (plan.dimensions.iter().filter(|d| d.placed.is_none()))
            .map(|d| &d.id)
            .collect();
        assert_eq!(undrawn, [id]);
        let reports: Vec<_> = (plan.problems.iter())
            .filter(|p| p.code == "view_plan_incomplete")
            .collect();
        assert_eq!(reports.len(), 1, "{:?}", plan.problems);
        assert_eq!(reports[0].subjects, std::slice::from_ref(id));
        assert!(reports[0].message.starts_with("Ø72 is not drawn"));
        let ops = serde_json::to_value(&reports[0].fix).unwrap();
        let fixed = draftwright::model::edit(&spec, &ops).unwrap();
        let plan = draftwright::model::plan(&a, &fixed).unwrap();
        assert_eq!(size(&plan, "ø72").as_deref(), Some("v:plan"), "{ops}");
    }
    // A threaded boss's diameter carries the thread as well, and may be placed there too.
    let spec: Spec = serde_json::from_value(serde_json::json!({
        "features": {"f:boss:f14": {"thread": {"designation": "M72x4"}}},
        "dimensions": {id: {"view": "side"}},
    }))
    .unwrap();
    let plan = draftwright::model::plan(&a, &spec).unwrap();
    let threaded = plan.dimensions.iter().find(|d| &d.id == id).unwrap();
    assert_eq!(threaded.view, "v:side");
    assert!(
        threaded
            .measurements
            .iter()
            .any(|m| m.parameter == "thread")
    );
    // With the plan and front views omitted too, the advice is to restore them.
    let spec: Spec = serde_json::from_value(
        serde_json::json!({"views": {"plan": {"omit": true}, "front": {"omit": true}}}),
    )
    .unwrap();
    let plan = draftwright::model::plan(&a, &spec).unwrap();
    let report = (plan.problems.iter())
        .find(|p| p.code == "view_plan_incomplete" && p.subjects.contains(id))
        .unwrap();
    assert!(report.message.contains("Restore the view"), "{report:?}");
}

/// draftwright#670: whether a view shows a boss is asked at the scale it is drawn, with the leader
/// search's own tolerance, so a diameter the side view can carry stays there, and one at a scale
/// where it cannot does not stop the sheet search.
#[test]
fn a_boss_view_is_judged_at_the_scale_drawn() {
    let step =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/parts/boss-in-tray.step.gz");
    let (_, a) = draftwright::model::analyse_native(&step).unwrap();
    for (scale, view, hidden) in [("1:5", "v:side", 0), ("1:1", "v:front", 1)] {
        let spec: Spec =
            serde_json::from_value(serde_json::json!({"sheet": {"size": "A0", "scale": scale}}))
                .unwrap();
        let plan = draftwright::model::plan(&a, &spec).unwrap();
        let d = plan.dimensions.iter().find(|d| d.label == "ø120").unwrap();
        assert!(d.placed.is_some(), "{scale}");
        assert_eq!(d.view, view, "{scale}");
        let found = (plan.problems.iter())
            .filter(|p| p.code == "leader_to_hidden_edge" && p.subjects.contains(&d.id))
            .count();
        assert_eq!(found, hidden, "{scale}: {:?}", plan.problems);
    }
    assert!(draftwright::model::plan(&a, &Spec::default()).is_ok());
}
