//! Authored quantities use exact B-rep evidence and the ordinary editing and ink pipeline.
#[path = "common/mcp_schema.rs"]
mod mcp_schema;

use draftwright::{
    api,
    items::Op,
    model::{self, Analysis, Spec, dimension_geometry::Reference},
    session::Session,
};
use serde_json::json;
use std::path::Path;

fn plate() -> (draftwright::haecceity::Part, Analysis) {
    model::analyse_native(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/parts/plate.step"),
    )
    .unwrap()
}
fn parse(v: serde_json::Value) -> Spec {
    serde_json::from_value(v).unwrap()
}
fn planes(a: &Analysis, k: usize) -> Vec<(String, f64)> {
    let mut refs: Vec<_> = a
        .dimension_references()
        .iter()
        .filter_map(|(id, rs)| match rs.as_slice() {
            [Reference::Plane { origin, normal, .. }] if normal[k].abs() > 1.0 - 1e-8 => {
                Some((id.clone(), origin[k]))
            }
            _ => None,
        })
        .collect();
    refs.sort_by(|p, q| p.1.total_cmp(&q.1));
    refs
}
fn width(a: &Analysis) -> serde_json::Value {
    let refs = planes(a, 0);
    json!({"between":[refs.first().unwrap().0,refs.last().unwrap().0],"along":"x","view":"front","tolerance":"±0.1","place":{"side":"below","lane":1}})
}
fn authored(a: &Analysis) -> Spec {
    parse(json!({"dimension_source":"authored","dimensions":{"d:authored:width":width(a)}}))
}

#[test]
fn authored_face_distance_is_measured_toleranced_placed_and_round_trips() {
    let (part, a) = plate();
    let s = authored(&a);
    let p = model::plan_recovered(&a, &s).unwrap();
    let d = p
        .dimensions
        .iter()
        .find(|d| d.id == "d:authored:width")
        .unwrap();
    assert_eq!(d.value, a.envelope[1][0] - a.envelope[0][0]);
    assert!(d.label.contains("±0.1"));
    assert!(d.placed.is_some());
    assert!(!d.default);
    assert!(d.from_spec.contains(&"between".into()));
    assert!(d.from_spec.contains(&"along".into()));
    assert!(d.from_spec.contains(&"tolerance".into()));
    assert!(
        d.measurements
            .iter()
            .any(|m| m.feature == "envelope" && m.parameter == "width.length")
    );
    assert!(p.omitted.iter().any(|o| o.id == "d:envelope/width.length"
        && matches!(&o.state,draftwright::items::State::Covered{by} if by=="d:authored:width")));
    let saved: Spec = serde_json::from_slice(&serde_json::to_vec(&p.spec).unwrap()).unwrap();
    let reloaded: Analysis = serde_json::from_slice(&serde_json::to_vec(&a).unwrap()).unwrap();
    assert_eq!(
        serde_json::to_value(&p).unwrap(),
        serde_json::to_value(model::plan_recovered(&reloaded, &saved).unwrap()).unwrap()
    );
    let font = draftwright::text::Font::new(api::MONO.to_vec()).unwrap();
    let drawing = model::render(&part, &a, &p, &font).unwrap();
    let mut marks = draftwright::lint::marks(&drawing);
    assert!(
        !draftwright::lint::check(&a, &marks)
            .iter()
            .any(|i| i.code == "authored_dimension_invalid")
    );
    marks
        .iter_mut()
        .find(|m| m.name == "d:authored:width")
        .unwrap()
        .text = "999 ±0.1".into();
    assert!(
        draftwright::lint::check(&a, &marks)
            .iter()
            .any(|i| i.code == "authored_dimension_invalid")
    );
}

#[test]
fn absent_override_keeps_the_default_and_legacy_analysis_works() {
    let (_, a) = plate();
    let p = model::plan_recovered(&a, &Spec::default()).unwrap();
    let mut legacy = a.clone();
    legacy.edge_ink.as_mut().unwrap().references.clear();
    let mut old = model::plan_recovered(&legacy, &Spec::default()).unwrap();
    // Provenance binds the entire Analysis. The new inventory must change its hash,
    // while every actual drawing decision stays exactly the same.
    assert_ne!(p.analysis_sha256, old.analysis_sha256);
    old.analysis_sha256 = p.analysis_sha256.clone();
    assert_eq!(
        serde_json::to_value(&p).unwrap(),
        serde_json::to_value(&old).unwrap()
    );
    assert!(
        model::plan_recovered(&legacy, &authored(&a))
            .unwrap_err()
            .message
            .contains("analyse the STEP again")
    );
}

#[test]
fn duplicates_are_refused_with_the_existing_owner_and_bad_references_are_actionable() {
    let (_, a) = plate();
    let mut s = authored(&a);
    s.dimension_source = model::DimensionSource::Auto;
    assert!(
        model::plan_recovered(&a, &s)
            .unwrap_err()
            .message
            .contains("contradicts")
    );
    s.envelope_tolerance = Some("±0.1".into());
    let p = model::plan_recovered(&a, &s).unwrap();
    assert!(p.problems.iter().any(|p| p.code == "duplicate_measurement"));
    assert!(
        p.dimensions
            .iter()
            .any(|d| d.id == "d:authored:width" && d.placed.is_some())
    );
    let mut s = authored(&a);
    s.dimensions
        .get_mut("d:authored:width")
        .unwrap()
        .between
        .as_mut()
        .unwrap()[0] = "face:v1:missing".into();
    let e = model::plan_recovered(&a, &s).unwrap_err();
    assert!(e.message.contains("Unknown reference"));
    assert!(e.message.contains("Analysis.edge_ink.references"));
    let mut s = authored(&a);
    s.dimensions.get_mut("d:authored:width").unwrap().along = Some("y".into());
    assert!(
        model::plan_recovered(&a, &s)
            .unwrap_err()
            .message
            .contains("no unique")
    );
}

fn coincident_locations() -> (draftwright::haecceity::Part, Analysis, String, Vec<String>) {
    let (part, a) = model::analyse_native(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/parts/synthetic_coincident_locations.step"),
    )
    .unwrap();
    let datum = planes(&a, 1).first().unwrap().0.clone();
    let holes: Vec<_> = a
        .features
        .iter()
        .filter(|f| f.kind == "hole")
        .map(|f| f.id.clone())
        .collect();
    assert_eq!(holes.len(), 2);
    (part, a, datum, holes)
}

#[test]
fn coincident_locations_on_different_features_are_drawn_and_fill_their_own_roles() {
    let (part, a, datum, holes) = coincident_locations();
    let font = draftwright::text::Font::new(api::MONO.to_vec()).unwrap();
    let unlocated =
        model::plan_recovered(&a, &parse(json!({"dimension_source":"authored"}))).unwrap();
    let drawing = model::render(&part, &a, &unlocated, &font).unwrap();
    let missing = draftwright::lint::lint(&a, &drawing);
    // Negative control: neither off-centre hole is exempt from y coverage.
    for hole in &holes {
        assert!(
            missing.iter().any(|f| f.code == "feature_not_located"
                && f.requirements
                    .iter()
                    .any(|r| r.feature == *hole && r.parameter == "location.length.y")),
            "{missing:?}"
        );
    }
    let mut dimensions = serde_json::Map::new();
    for (i, hole) in holes.iter().enumerate() {
        dimensions.insert(
            format!("d:authored:hole{i}_y"),
            json!({"between":[format!("axis:{hole}"),datum],"along":"y","view":"plan"}),
        );
    }
    let s = parse(json!({"dimension_source":"authored","dimensions":dimensions}));
    let p = model::plan_recovered(&a, &s).unwrap();
    for (i, hole) in holes.iter().enumerate() {
        let id = format!("d:authored:hole{i}_y");
        let d = p.dimensions.iter().find(|d| d.id == id).unwrap();
        assert_eq!(d.value, 12.0);
        assert!(d.placed.is_some());
        assert!(
            d.measurements
                .iter()
                .any(|m| m.feature == *hole && m.parameter == "location.length.y")
        );
        assert!(!d.measurements.iter().any(|m| m.feature == holes[1 - i]));
    }
    let drawing = model::render(&part, &a, &p, &font).unwrap();
    let findings = draftwright::lint::lint(&a, &drawing);
    // Equal stations locate distinct holes: these are separate requirements,
    // not repeated claims of one physical feature's measurement.
    assert!(!findings.iter().any(|f| f.code == "duplicate_measurement"));
    for hole in &holes {
        assert!(
            !findings.iter().any(|f| f
                .requirements
                .iter()
                .any(|r| r.feature == *hole && r.parameter == "location.length.y")),
            "{findings:?}"
        );
    }
}

#[test]
fn coincident_location_on_the_same_feature_warns() {
    let (_, a, datum, holes) = coincident_locations();
    let owner = format!("d:{}/location.length.y", holes[0]);
    let s = parse(json!({"dimensions":{
        "d:authored:hole_y":{"between":[format!("axis:{}",holes[0]),datum],"along":"y"}
    }}));
    let p = model::plan_recovered(&a, &s).unwrap();
    assert!(
        p.problems
            .iter()
            .any(|f| f.code == "duplicate_measurement" && f.subjects.contains(&owner))
    );
    assert!(
        p.dimensions
            .iter()
            .any(|d| d.id == "d:authored:hole_y" && d.placed.is_some())
    );
}

#[test]
fn an_automatic_owners_additional_feature_claim_is_also_a_k6_duplicate() {
    let (_, a, datum, holes) = coincident_locations();
    let owner = format!("d:{}/location.length.y", holes[0]);
    let automatic = model::plan_recovered(&a, &Spec::default()).unwrap();
    let d = automatic.dimensions.iter().find(|d| d.id == owner).unwrap();
    for hole in &holes {
        assert!(
            d.measurements
                .iter()
                .any(|m| m.feature == *hole && m.parameter == "location.length.y")
        );
    }
    for source in ["auto", "authored"] {
        let mut spec = json!({"dimension_source":source,"dimensions":{
            "d:authored:other_y":{"between":[format!("axis:{}",holes[1]),datum],"along":"y","view":"plan"}
        }});
        if source == "authored" {
            spec["dimensions"][&owner] = json!({"view":"plan"});
        }
        let s = parse(spec);
        let p = model::plan_recovered(&a, &s).unwrap();
        assert!(
            p.problems
                .iter()
                .any(|f| f.code == "duplicate_measurement" && f.subjects.contains(&owner))
        );
        assert!(
            p.dimensions
                .iter()
                .any(|d| d.id == "d:authored:other_y" && d.placed.is_some())
        );
    }
}

#[test]
fn an_authored_location_preserves_the_automatic_owners_shared_coverage() {
    let (part, a, datum, holes) = coincident_locations();
    let owner = format!("d:{}/location.length.y", holes[0]);
    let s = parse(json!({"dimension_source":"authored","dimensions":{
        "d:authored:h1y":{"between":[format!("axis:{}",holes[0]),datum],"along":"y","view":"plan"}
    }}));
    let p = model::plan_recovered(&a, &s).unwrap();
    let d = p
        .dimensions
        .iter()
        .find(|d| d.id == "d:authored:h1y")
        .unwrap();
    for hole in &holes {
        assert!(
            d.measurements
                .iter()
                .any(|m| m.feature == *hole && m.parameter == "location.length.y")
        );
    }
    assert!(p.omitted.iter().any(|o| o.id == owner
        && matches!(&o.state,draftwright::items::State::Covered{by} if by == "d:authored:h1y")));
    assert!(
        !p.problems
            .iter()
            .any(|f| f.code == "dimension_not_authored" && f.subjects.contains(&owner))
    );
    let font = draftwright::text::Font::new(api::MONO.to_vec()).unwrap();
    let drawing = model::render(&part, &a, &p, &font).unwrap();
    let findings = draftwright::lint::lint(&a, &drawing);
    for hole in &holes {
        assert!(
            !findings.iter().any(|f| f
                .requirements
                .iter()
                .any(|r| r.feature == *hole && r.parameter == "location.length.y")),
            "{findings:?}"
        );
    }
}

#[test]
fn shared_location_credit_requires_the_shared_measurement_for_both_sources() {
    let (part, a, datum, holes) = coincident_locations();
    let font = draftwright::text::Font::new(api::MONO.to_vec()).unwrap();
    for source in ["auto", "authored"] {
        let spec = if source == "auto" {
            Spec::default()
        } else {
            parse(json!({"dimension_source":"authored","dimensions":{
                "d:authored:h1y":{"between":[format!("axis:{}",holes[0]),datum],"along":"y","view":"plan"}
            }}))
        };
        let owner = if source == "auto" {
            format!("d:{}/location.length.y", holes[0])
        } else {
            "d:authored:h1y".into()
        };
        let plan = model::plan_recovered(&a, &spec).unwrap();
        let drawing = model::render(&part, &a, &plan, &font).unwrap();
        let mut marks = draftwright::lint::marks(&drawing);
        let missing = |marks: &[draftwright::lint::Mark], hole: &str| {
            draftwright::lint::check(&a, marks).iter().any(|f| {
                f.requirements
                    .iter()
                    .any(|r| r.feature == hole && r.parameter == "location.length.y")
            })
        };
        for hole in &holes {
            assert!(!missing(&marks, hole), "{source}: {hole}");
        }
        let mark = marks.iter_mut().find(|m| m.name == owner).unwrap();
        let before = mark.claims.len();
        mark.claims
            .retain(|c| c.feature != holes[1] || c.parameter != "location.length.y");
        assert!(mark.claims.len() < before, "{source}: missing shared claim");
        assert!(!missing(&marks, &holes[0]), "{source}: primary axis");
        assert!(missing(&marks, &holes[1]), "{source}: unclaimed peer axis");
    }
}

#[test]
fn a_hole_to_hole_pitch_does_not_absolutely_locate_either_hole() {
    let (part, a, _, holes) = coincident_locations();
    let s = parse(json!({"dimension_source":"authored","dimensions":{
        "d:authored:pitch":{"between":[format!("axis:{}",holes[0]),format!("axis:{}",holes[1])],"along":"x","view":"plan"}
    }}));
    let p = model::plan_recovered(&a, &s).unwrap();
    let d = p
        .dimensions
        .iter()
        .find(|d| d.id == "d:authored:pitch")
        .unwrap();
    assert!(d.placed.is_some());
    assert_eq!(d.value, 25.0);
    assert!(
        !d.measurements
            .iter()
            .any(|m| m.parameter.starts_with("location.length."))
    );
    let font = draftwright::text::Font::new(api::MONO.to_vec()).unwrap();
    let drawing = model::render(&part, &a, &p, &font).unwrap();
    let findings = draftwright::lint::lint(&a, &drawing);
    for hole in &holes {
        assert!(
            findings.iter().any(|f| f.code == "feature_not_located"
                && f.requirements
                    .iter()
                    .any(|r| r.feature == *hole && r.parameter == "location.length.x")),
            "{findings:?}"
        );
    }
}

#[test]
fn a_face_axis_alias_and_reversed_references_still_name_the_same_feature() {
    let (_, a, datum, holes) = coincident_locations();
    let cylinder = cylinder_face(&a, &holes[0]);
    let mut s = parse(json!({"dimension_source":"authored","dimensions":{
        "d:authored:first":{"between":[format!("axis:{}",holes[0]),datum],"along":"y","view":"plan"},
        "d:authored:second":{"between":[datum,format!("axis:{cylinder}")],"along":"true","view":"side"}
    }}));
    let p = model::plan_recovered(&a, &s).unwrap();
    assert!(p.problems.iter().any(|f| f.code == "duplicate_measurement"));
    for id in ["d:authored:first", "d:authored:second"] {
        assert!(
            p.dimensions
                .iter()
                .any(|d| d.id == id && d.placed.is_some())
        );
    }
    s.dimensions.get_mut("d:authored:first").unwrap().tolerance = Some("±0.1".into());
    s.dimensions.get_mut("d:authored:second").unwrap().tolerance = Some("±0.2".into());
    assert!(
        model::plan_recovered(&a, &s)
            .unwrap_err()
            .message
            .contains("contradicts")
    );
    s.dimensions.get_mut("d:authored:second").unwrap().tolerance = Some("+0.10 -0.100".into());
    let p = model::plan_recovered(&a, &s).unwrap();
    assert!(p.problems.iter().any(|p| p.code == "duplicate_measurement"));
}

fn cylinder_face(a: &Analysis, feature: &str) -> String {
    let hole = a.features.iter().find(|f| f.id == feature).unwrap();
    a.dimension_references()
        .iter()
        .find_map(|(key, rs)| {
            let [Reference::Cylinder { bounds, .. }] = rs.as_slice() else {
                return None;
            };
            hole.faces
                .iter()
                .any(|&i| {
                    a.face_attachments[i].bounds.is_some_and(|b| {
                        (0..3).all(|k| {
                            (b[k] - bounds[0][k]).abs() < 1e-6
                                && (b[k + 3] - bounds[1][k]).abs() < 1e-6
                        })
                    })
                })
                .then(|| key.clone())
        })
        .unwrap()
}

#[test]
fn a_face_axis_alias_does_not_inherit_an_unmeasurable_compound_axis() {
    let (_, mut a, datum, holes) = coincident_locations();
    let mut compound = a
        .features
        .iter()
        .find(|f| f.id == holes[0])
        .unwrap()
        .clone();
    compound.id = "f:compound:1".into();
    compound.kind = "multi_axis_fixture".into();
    compound.faces.extend(
        a.features
            .iter()
            .find(|f| f.id == holes[1])
            .unwrap()
            .faces
            .iter()
            .copied(),
    );
    a.features.push(compound);
    assert!(a.dimension_reference("axis:f:compound:1").is_err());

    let mut s = parse(json!({"dimensions":{
        "d:authored:alias":{"between":[format!("axis:{}",cylinder_face(&a,&holes[0])),datum],"along":"y","view":"plan"}
    }}));
    let owner = format!("d:{}/location.length.y", holes[0]);
    let p = model::plan_recovered(&a, &s).unwrap();
    assert!(
        p.problems
            .iter()
            .any(|f| f.code == "duplicate_measurement" && f.subjects.contains(&owner))
    );
    assert!(
        p.dimensions
            .iter()
            .any(|d| d.id == "d:authored:alias" && d.placed.is_some())
    );

    // Sharing a face does not give the compound a measurable feature axis or
    // turn the hole's location into a statement about that compound.
    s.dimension_source = model::DimensionSource::Authored;
    let p = model::plan_recovered(&a, &s).unwrap();
    let d = p
        .dimensions
        .iter()
        .find(|d| d.id == "d:authored:alias")
        .unwrap();
    assert!(
        d.measurements
            .iter()
            .any(|m| m.feature == holes[0] && m.parameter == "location.length.y")
    );
    assert!(!d.measurements.iter().any(|m| m.feature == "f:compound:1"));
}

#[test]
fn a_face_axis_shared_by_measurable_features_is_refused_with_its_candidates() {
    let (_, mut a, datum, holes) = coincident_locations();
    let cylinder = cylinder_face(&a, &holes[0]);
    let mut alias = a
        .features
        .iter()
        .find(|f| f.id == holes[0])
        .unwrap()
        .clone();
    alias.id = "f:shared:1".into();
    a.features.push(alias);
    assert!(a.dimension_reference("axis:f:shared:1").is_ok());
    let s = parse(json!({"dimension_source":"authored","dimensions":{
        "d:authored:ambiguous":{"between":[format!("axis:{cylinder}"),datum],"along":"y","view":"plan"}
    }}));
    let e = model::plan_recovered(&a, &s).unwrap_err();
    assert!(e.message.contains("ambiguous"), "{e:?}");
    assert!(
        e.message.contains(&holes[0]) && e.message.contains("f:shared:1"),
        "{e:?}"
    );
    assert_eq!(
        e.choices,
        [format!("axis:{}", holes[0]), "axis:f:shared:1".into()]
    );
}

#[test]
fn vertex_true_distance_edge_angle_and_face_angle_are_authored() {
    let (_, a) = plate();
    let points: Vec<_> = a
        .dimension_references()
        .iter()
        .filter_map(|(id, rs)| match rs.as_slice() {
            [Reference::Vertex { point, .. }] => Some((id, point)),
            _ => None,
        })
        .collect();
    let (p, q) = points
        .iter()
        .flat_map(|p| points.iter().map(move |q| (p, q)))
        .find(|(p, q)| {
            (p.1[1] - q.1[1]).abs() < 1e-6
                && (p.1[0] - q.1[0]).abs() > 1e-3
                && (p.1[2] - q.1[2]).abs() > 1e-3
        })
        .unwrap();
    let value = ((p.1[0] - q.1[0]).powi(2) + (p.1[2] - q.1[2]).powi(2)).sqrt();
    let s = parse(
        json!({"dimensions":{"d:authored:diagonal":{"between":[p.0,q.0],"along":"true","view":"front"}}}),
    );
    let plan = model::plan_recovered(&a, &s).unwrap();
    let d = plan
        .dimensions
        .iter()
        .find(|d| d.id == "d:authored:diagonal")
        .unwrap();
    assert!((d.value - value).abs() < 1e-8);
    assert!(d.placed.is_some());
    let x = planes(&a, 0);
    let z = planes(&a, 2);
    let s = parse(
        json!({"dimensions":{"d:authored:angle":{"kind":"angle","between":[x[0].0,z[0].0],"view":"front"}}}),
    );
    let plan = model::plan_recovered(&a, &s).unwrap();
    let d = plan
        .dimensions
        .iter()
        .find(|d| d.id == "d:authored:angle")
        .unwrap();
    assert_eq!(d.kind, "angular");
    assert!((d.value - 90.0).abs() < 1e-8);
    assert!(d.placed.is_some());
    let edges: Vec<_> = a
        .dimension_references()
        .iter()
        .filter_map(|(id, rs)| match rs.as_slice() {
            [Reference::Edge { ends, .. }] => Some((id, ends)),
            _ => None,
        })
        .collect();
    let (e, f) = edges
        .iter()
        .flat_map(|e| edges.iter().map(move |f| (e, f)))
        .find(|(e, f)| {
            e.0 != f.0 && e.1.iter().any(|p| f.1.contains(p)) && {
                let u = [0, 1, 2].map(|k| e.1[1][k] - e.1[0][k]);
                let v = [0, 1, 2].map(|k| f.1[1][k] - f.1[0][k]);
                (0..3).map(|k| u[k] * v[k]).sum::<f64>().abs() < 1e-8
            }
        })
        .unwrap();
    let s = parse(json!({"dimensions":{"d:authored:edges":{"kind":"angle","between":[e.0,f.0]}}}));
    assert!(
        model::plan_recovered(&a, &s)
            .unwrap()
            .dimensions
            .iter()
            .any(|d| d.id == "d:authored:edges" && d.placed.is_some())
    );
}

#[test]
fn session_preview_commit_undo_and_redo_create_and_remove_dimensions() {
    let (part, a) = plate();
    let value = width(&a);
    let mut session = Session::new(part, a, Spec::default()).unwrap();
    let ops = vec![
        Op::set("dimension_source", json!("authored")),
        Op::set("dimensions/d:authored:width", value),
    ];
    let before = serde_json::to_value(session.spec()).unwrap();
    session.apply(&ops, false).unwrap();
    assert_eq!(serde_json::to_value(session.spec()).unwrap(), before);
    session.apply(&ops, true).unwrap();
    assert!(
        session
            .item("d:authored:width")
            .unwrap()
            .anchors
            .iter()
            .any(|s| s.starts_with("face:v1:"))
    );
    let options = session.options("d:authored:width").unwrap();
    assert!(!options.placements.is_empty());
    assert!(
        options
            .settable
            .contains_key("dimensions/d:authored:width/between")
    );
    session.undo().unwrap();
    assert!(session.spec().dimensions.is_empty());
    session.redo().unwrap();
    assert!(session.spec().dimensions.contains_key("d:authored:width"));
    let last = serde_json::to_value(session.spec()).unwrap();
    assert!(
        session
            .apply(
                &[Op::set(
                    "dimensions/d:authored:width/between",
                    json!(["face:bad", "face:worse"])
                )],
                true
            )
            .is_err()
    );
    assert_eq!(serde_json::to_value(session.spec()).unwrap(), last);
}

#[test]
fn edit_rejects_incomplete_or_geometric_intent_and_refuses_ambiguity() {
    for entry in [
        json!({"kind":"radius","between":["a","b"]}),
        json!({"kind":"bogus","between":["a"]}),
        json!({"between":["a","b"],"along":"u"}),
        json!({"between":["a","b"],"value":10}),
    ] {
        assert!(
            model::edit(
                &Spec::default(),
                &json!([{"op":"set","path":"dimensions/d:authored:test","value":entry}])
            )
            .is_err()
        );
    }
    let (_, mut a) = plate();
    let s = authored(&a);
    let key = s.dimensions["d:authored:width"].between.as_ref().unwrap()[0].clone();
    let rs = a
        .edge_ink
        .as_mut()
        .unwrap()
        .references
        .get_mut(&key)
        .unwrap();
    rs.push(rs[0].clone());
    assert!(
        model::plan_recovered(&a, &s)
            .unwrap_err()
            .message
            .contains("ambiguous")
    );
}

#[path = "common/corpus.rs"]
mod corpus;

#[test]
fn cylinders_spheres_and_axis_offsets_are_measured_and_linted() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/parts/mounting_plate.step");
    let (part, a) = model::analyse_native(&fixture).unwrap();
    let (cylinder, radius) = a
        .dimension_references()
        .iter()
        .find_map(|(id, rs)| match rs.as_slice() {
            [Reference::Cylinder { radius, .. }] => Some((id.clone(), *radius)),
            _ => None,
        })
        .unwrap();
    for (kind, value) in [("diameter", 2.0 * radius), ("radius", radius)] {
        let s = parse(
            json!({"dimension_source":"authored","dimensions":{"d:authored:size":{"kind":kind,"between":[cylinder],"tolerance":"±0.05"}}}),
        );
        let p = model::plan_recovered(&a, &s).unwrap();
        let d = p
            .dimensions
            .iter()
            .find(|d| d.id == "d:authored:size")
            .unwrap();
        assert!((d.value - value).abs() < 1e-8);
        assert!(d.placed.is_some());
        assert!(d.label.contains("±0.05"));
        let font = draftwright::text::Font::new(api::MONO.to_vec()).unwrap();
        let drawing = model::render(&part, &a, &p, &font).unwrap();
        assert!(
            !draftwright::lint::lint(&a, &drawing)
                .iter()
                .any(|i| i.code == "authored_dimension_invalid")
        );
        let mut bad = draftwright::lint::marks(&drawing);
        bad.iter_mut()
            .find(|m| m.name == "d:authored:size")
            .unwrap()
            .text = "R999 ±0.05".into();
        assert!(
            draftwright::lint::check(&a, &bad)
                .iter()
                .any(|i| i.code == "authored_dimension_invalid")
        );
        let mut duplicate = s.clone();
        duplicate.dimension_source = model::DimensionSource::Auto;
        assert!(
            model::plan_recovered(&a, &duplicate)
                .unwrap_err()
                .message
                .contains("contradicts")
        );
        duplicate
            .dimensions
            .get_mut("d:authored:size")
            .unwrap()
            .tolerance = None;
        let p = model::plan_recovered(&a, &duplicate).unwrap();
        assert!(p.problems.iter().any(|p| p.code == "duplicate_measurement"));
        assert!(
            p.dimensions
                .iter()
                .any(|d| d.id == "d:authored:size" && d.placed.is_some())
        );
    }
    let x = planes(&a, 0);
    let s = parse(
        json!({"dimension_source":"authored","dimensions":{"d:authored:offset":{"between":[x[0].0,format!("axis:{cylinder}")],"along":"x"}}}),
    );
    let p = model::plan_recovered(&a, &s).unwrap();
    assert!(
        p.dimensions
            .iter()
            .any(|d| d.id == "d:authored:offset" && d.placed.is_some())
    );
    let Some(corpus) = corpus::dir() else { return };
    let (_, sphere) = model::analyse_native(&corpus.join("nist/nist_ctc_04_asme1_rd.stp")).unwrap();
    let (id, radius) = sphere
        .dimension_references()
        .iter()
        .find_map(|(id, rs)| match rs.as_slice() {
            [Reference::Sphere { radius, .. }] => Some((id, *radius)),
            _ => None,
        })
        .expect("ctc04 spherical face");
    for (kind, expected) in [("radius", radius), ("diameter", radius * 2.0)] {
        let s = parse(
            json!({"dimension_source":"authored","dimensions":{"d:authored:sphere":{"kind":kind,"between":[id]}}}),
        );
        let p = model::plan_recovered(&sphere, &s).unwrap();
        let d = p
            .dimensions
            .iter()
            .find(|d| d.id == "d:authored:sphere")
            .unwrap();
        assert_eq!(d.value, expected);
        assert!(d.placed.is_some());
    }
}

#[test]
fn authored_precision_pins_and_duplicate_authored_quantities() {
    let (_, a) = plate();
    let mut s = authored(&a);
    s.precision.insert("d:authored:width".into(), 3);
    s.dimensions
        .get_mut("d:authored:width")
        .unwrap()
        .place
        .as_mut()
        .unwrap()
        .pinned = true;
    let p = model::plan_recovered(&a, &s).unwrap();
    let d = p
        .dimensions
        .iter()
        .find(|d| d.id == "d:authored:width")
        .unwrap();
    assert!(
        d.label.starts_with(&format!("{:.3}", d.value)),
        "{}",
        d.label
    );
    assert!(d.placed.is_some());
    s.dimensions.insert(
        "d:authored:second".into(),
        s.dimensions["d:authored:width"].clone(),
    );
    let p = model::plan_recovered(&a, &s).unwrap();
    assert!(p.problems.iter().any(|p| p.code == "duplicate_measurement"));
    for id in ["d:authored:width", "d:authored:second"] {
        assert!(
            p.dimensions
                .iter()
                .any(|d| d.id == id && d.placed.is_some())
        );
    }
}

#[test]
fn authored_linear_fit_is_class_only_and_requires_one_tolerance_owner() {
    let (_, a) = plate();
    let mut s = authored(&a);
    let d = s.dimensions.get_mut("d:authored:width").unwrap();
    d.tolerance = None;
    d.fit = Some("H7".into());
    let p = model::plan_recovered(&a, &s).unwrap();
    let d = p
        .dimensions
        .iter()
        .find(|d| d.id == "d:authored:width")
        .unwrap();
    assert!(d.label.ends_with(" H7"), "{}", d.label);
    assert!(d.from_spec.contains(&"fit".into()));
    s.dimensions.get_mut("d:authored:width").unwrap().tolerance = Some("±0.1".into());
    assert!(model::plan_recovered(&a, &s).is_err());
}

#[test]
fn saved_v1_reference_keys_keep_resolving() {
    let (_, a) = plate();
    let saved: Spec =
        serde_json::from_str(include_str!("fixtures/identity/authored.spec2.json")).unwrap();
    assert_eq!(saved.schema, "draftwright.spec/2");
    let p = model::plan_recovered(&a, &saved).unwrap();
    assert_eq!(p.spec.schema, "draftwright.spec/3");
    let d = p
        .dimensions
        .iter()
        .find(|d| d.id == "d:authored:width")
        .unwrap();
    assert_eq!(d.value, 60.0);
    assert_eq!(d.label, "60 ±0.1");
    assert!(d.placed.is_some());
}

#[test]
fn obtuse_face_and_edge_angles_keep_the_physical_included_sector() {
    let (_, mut a) = plate();
    let height = 5.0 * 3.0f64.sqrt();
    let records = a.edge_ink.as_mut().unwrap();
    records.references.insert(
        "face:test-horizontal".into(),
        vec![Reference::Plane {
            membership: Default::default(),
            origin: [0.0; 3],
            normal: [0.0, 0.0, 1.0],
            bounds: [[0.0, -1.0, 0.0], [10.0, 1.0, 0.0]],
        }],
    );
    records.references.insert(
        "face:test-inclined".into(),
        vec![Reference::Plane {
            membership: Default::default(),
            origin: [0.0; 3],
            normal: [3.0f64.sqrt() / 2.0, 0.0, 0.5],
            bounds: [[-5.0, -1.0, 0.0], [0.0, 1.0, height]],
        }],
    );
    records.references.insert(
        "edge:test-horizontal".into(),
        vec![Reference::Edge {
            membership: Default::default(),
            ends: [[0.0; 3], [10.0, 0.0, 0.0]],
        }],
    );
    records.references.insert(
        "edge:test-inclined".into(),
        vec![Reference::Edge {
            membership: Default::default(),
            ends: [[-5.0, 0.0, height], [0.0; 3]],
        }],
    );
    for prefix in ["face", "edge"] {
        let refs = vec![
            format!("{prefix}:test-horizontal"),
            format!("{prefix}:test-inclined"),
        ];
        assert!((a.measure_references(&refs, "angle", None).unwrap().value - 120.0).abs() < 1e-9);
        let s = parse(
            json!({"dimensions":{"d:authored:obtuse":{"kind":"angle","between":refs,"view":"front"}}}),
        );
        let p = model::plan_recovered(&a, &s).unwrap();
        let d = p
            .dimensions
            .iter()
            .find(|d| d.id == "d:authored:obtuse")
            .unwrap();
        assert!((d.value - 120.0).abs() < 1e-9);
        assert_eq!(d.label, "120°");
        assert!(d.placed.is_some());
    }
}

#[test]
fn angular_editor_options_offer_radial_placement_without_inapplicable_sides() {
    let (part, a) = plate();
    let x = planes(&a, 0);
    let z = planes(&a, 2);
    let s = parse(
        json!({"dimensions":{"d:authored:angle":{"kind":"angle","between":[x[0].0,z.last().unwrap().0],"view":"front"}}}),
    );
    let session = Session::new(part, a, s).unwrap();
    let options = session.options("d:authored:angle").unwrap();
    assert!(!options.placements.is_empty());
    assert!(
        options
            .placements
            .iter()
            .all(|p| p.side.is_none() && p.view.as_deref() == Some("front"))
    );
    assert_eq!(
        options.settable["dimensions/d:authored:angle/place/side"]["choices"],
        json!([])
    );
    assert_eq!(
        options.settable["dimensions/d:authored:angle/place/view"]["choices"],
        json!(["front"])
    );
}

#[test]
fn authored_corner_angle_keeps_the_plate_sheet_and_scale() {
    let (_, a) = plate();
    let before = model::plan_recovered(&a, &Spec::default()).unwrap();
    let x = planes(&a, 0);
    let z = planes(&a, 2);
    let s = parse(json!({"dimensions":{"d:authored:corner":{
        "kind":"angle", "between":[x[0].0,z.last().unwrap().0],
        "view":"front", "tolerance":"±0.5"
    }}}));
    let after = model::plan_recovered(&a, &s).unwrap();
    assert_eq!(before.sheet.size, "A4");
    assert_eq!(after.sheet.size, before.sheet.size);
    assert_eq!(
        after.sheet.scale, before.sheet.scale,
        "{:?}",
        after.problems
    );
    let d = after
        .dimensions
        .iter()
        .find(|d| d.id == "d:authored:corner")
        .unwrap();
    let p = d.placed.as_ref().unwrap();
    // A corner arc must remain local, regardless of how far away the face centres are.
    let extent = |k: usize| {
        let coords: Vec<_> = p.lines.iter().flatten().map(|q| q[k]).collect();
        coords.iter().copied().fold(f64::NEG_INFINITY, f64::max)
            - coords.iter().copied().fold(f64::INFINITY, f64::min)
    };
    assert!(extent(0) < 30.0 && extent(1) < 30.0, "{p:?}");
    let front = after.views.iter().find(|v| v.id == "v:front").unwrap();
    let half = [
        0.5 * front.scale * (a.envelope[1][0] - a.envelope[0][0]),
        0.5 * front.scale * (a.envelope[1][2] - a.envelope[0][2]),
    ];
    for q in p.lines.iter().skip(2).flatten() {
        assert!(
            q[0] <= front.at[0] - half[0]
                || q[0] >= front.at[0] + half[0]
                || q[1] <= front.at[1] - half[1]
                || q[1] >= front.at[1] + half[1],
            "the corner arc enters the outline: {q:?}"
        );
    }

    assert!(
        !after.problems.iter().any(|p| p.severity == "error"),
        "{:?}",
        after.problems
    );
}

#[test]
fn authored_corner_on_fixed_paper_spends_only_remaining_gutter_slack() {
    let (_, a) = plate();
    let x = planes(&a, 0);
    let z = planes(&a, 2);
    for gutter in [0, 25, 1000] {
        let spec = parse(json!({
            "sheet":{"size":"A4","scale":"2:1","view_gutter":gutter},
            "dimensions":{"d:authored:corner":{
                "kind":"angle", "between":[x[0].0,z.last().unwrap().0],
                "view":"front", "tolerance":"±0.5"
            }}
        }));
        let p = model::plan_recovered(&a, &spec).unwrap();
        assert_eq!((&*p.sheet.size, &*p.sheet.scale), ("A4", "2:1"));
        assert!(
            !p.problems
                .iter()
                .any(|p| p.code == "page_fit_uncertain" || p.code == "annotation_off_sheet"),
            "gutter {gutter}: {:?}",
            p.problems
        );
    }
}

// Independent of the placer's collision helper: include the rendered arrow flares.
fn dimension_strokes(p: &draftwright::dims::Placed) -> Vec<[[f64; 2]; 2]> {
    let mut lines = p.lines.clone();
    for [tip, tail] in &p.arrows {
        let d = [tail[0] - tip[0], tail[1] - tip[1]];
        let k = 0.45 / d[0].hypot(d[1]);
        let left = [tail[0] - k * d[1], tail[1] + k * d[0]];
        let right = [tail[0] + k * d[1], tail[1] - k * d[0]];
        lines.extend([[*tip, left], [left, right], [right, *tip]]);
    }
    lines
}

fn strokes_cross(a: [[f64; 2]; 2], b: [[f64; 2]; 2]) -> bool {
    let orient = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| {
        (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
    };
    orient(a[0], a[1], b[0]) * orient(a[0], a[1], b[1]) < -1e-12
        && orient(b[0], b[1], a[0]) * orient(b[0], b[1], a[1]) < -1e-12
}

#[test]
fn authored_aligned_span_clears_dimension_lines_extensions_and_arrowheads() {
    let (_, a) = plate();
    let vertices: Vec<_> = a
        .dimension_references()
        .iter()
        .filter_map(|(id, rs)| match rs.as_slice() {
            [Reference::Vertex { point, .. }] => Some((id, point)),
            _ => None,
        })
        .collect();
    let (p, q) = vertices
        .iter()
        .flat_map(|p| vertices.iter().map(move |q| (p, q)))
        .find(|(p, q)| {
            (p.1[1] - q.1[1]).abs() < 1e-7
                && (p.1[0] - q.1[0]).abs() > 1e-3
                && (p.1[2] - q.1[2]).abs() > 1e-3
        })
        .unwrap();
    for place in [json!(null), json!({"side":"below","lane":1})] {
        let s = parse(
            json!({"sheet":{"size":"A4"},"dimensions":{"d:authored:diagonal":{
                "between":[p.0,q.0], "along":"true", "view":"front",
                "tolerance":"±0.1", "place":place
            }}}),
        );
        let plan = model::plan_recovered(&a, &s).unwrap();
        let diagonal = plan
            .dimensions
            .iter()
            .find(|d| d.id == "d:authored:diagonal")
            .unwrap();
        let placed = diagonal.placed.as_ref().unwrap();
        assert_eq!(plan.sheet.size, "A4");
        let strokes = dimension_strokes(placed);
        for other in plan.dimensions.iter().filter(|d| d.id != diagonal.id) {
            let Some(other_placed) = &other.placed else {
                continue;
            };
            for line in &strokes {
                for other_line in dimension_strokes(other_placed) {
                    assert!(
                        !strokes_cross(*line, other_line),
                        "diagonal crosses {}: {line:?}, {other_line:?}",
                        other.id
                    );
                }
            }
        }
        // The parallel offset should use short perpendicular witnesses. The unpinned
        // below/lane-1 hint found that side obstructed until the 3 mm frame gutter (2026-10-25)
        // re-spaced the plate; it is now honoured, one lane (7 mm) further out.
        let limit = if place.is_null() { 20.0 } else { 20.0 + 7.0 };
        for [a, b] in placed.lines.iter().take(2) {
            assert!((b[0] - a[0]).hypot(b[1] - a[1]) < limit, "{placed:?}");
        }
    }
}

#[test]
fn authored_dimensions_keep_label_overrides_geometry_schema_and_live_lint() {
    let (part, a) = plate();
    let base = authored(&a);
    let original = model::plan_recovered(&a, &base).unwrap();
    let old = original
        .dimensions
        .iter()
        .find(|d| d.id == "d:authored:width")
        .unwrap();
    let schema = mcp_schema::with_full_spec("get_spec", true);
    for style in ["basic", "reference"] {
        let mut value = serde_json::to_value(&base).unwrap();
        let entry = &mut value["dimensions"]["d:authored:width"];
        entry["kind"] = json!("linear");
        entry["text"] = json!({"prefix":"TYP", "suffix":"AFTER PLATING"});
        entry["style"] = json!(style);
        draftwright::mcp::validate(&schema, &json!({"spec_version":"v", "spec":value})).unwrap();
        for (field, bad) in [
            ("kind", json!("bad")),
            ("between", json!([])),
            ("along", json!("bad")),
            ("text", json!({"suffix":42})),
            ("style", json!("bad")),
        ] {
            let mut invalid = value.clone();
            invalid["dimensions"]["d:authored:width"][field] = bad;
            assert!(
                draftwright::mcp::validate(&schema, &json!({"spec_version":"v", "spec":invalid}))
                    .is_err(),
                "{field}"
            );
        }
        let spec: Spec = serde_json::from_value(value).unwrap();
        let saved: Spec = serde_json::from_slice(&serde_json::to_vec(&spec).unwrap()).unwrap();
        assert_eq!(spec, saved);
        let plan = model::plan_recovered(&a, &saved).unwrap();
        let d = plan.dimensions.iter().find(|d| d.id == old.id).unwrap();
        let label = format!("TYP {} AFTER PLATING", old.label);
        assert_eq!(
            d.label,
            if style == "reference" {
                format!("({label})")
            } else {
                label
            }
        );
        assert_eq!(d.value, old.value);
        assert_eq!(d.measurements, old.measurements);
        assert!(d.placed.is_some());
        for field in [
            "kind",
            "between",
            "along",
            "text",
            &format!("style.{style}"),
        ] {
            assert!(d.from_spec.iter().any(|f| f == field), "{field}");
        }
        let font = draftwright::text::Font::new(api::MONO.to_vec()).unwrap();
        let drawing = model::render(&part, &a, &plan, &font).unwrap();
        let mut marks = draftwright::lint::marks(&drawing);
        assert!(
            !draftwright::lint::check(&a, &marks)
                .iter()
                .any(|i| i.code == "authored_dimension_invalid")
        );
        assert!(
            !draftwright::lint::structural::check(&drawing)
                .iter()
                .any(|i| i.code == "label_vs_measured")
        );
        marks.iter_mut().find(|m| m.name == old.id).unwrap().text = "999 ±0.1".into();
        assert!(
            draftwright::lint::check(&a, &marks)
                .iter()
                .any(|i| i.code == "authored_dimension_invalid")
        );
    }
}

/// The independent fixture has a 40-long pocket starting 40 from the left.
/// Its centre at 60 is deliberately absent from the authored drawing.
/// Build independent B-reps in test scratch; no local repro or generated STEP blob is stored.
fn location_fixture(name: &str) -> std::path::PathBuf {
    static DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let out = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("location-fixtures-{}", std::process::id()));
        let status = std::process::Command::new("python3")
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tools/make_location_fixture.py"))
            .arg("--out")
            .arg(&out)
            .status()
            .expect("stdlib Python fixture writer");
        assert!(
            status.success(),
            "synthetic location fixture generation failed"
        );
        out
    })
    .join(name)
}

fn pocket_fixture() -> (draftwright::haecceity::Part, Analysis, String) {
    let (part, a) = model::analyse_native(&location_fixture("pocket.step")).unwrap();
    // The family still requires both locations when no printed chain supplies them.
    assert!(!draftwright::lint::pockets::coverage(&a, &[]).is_empty());
    let pocket = draftwright::lint::pockets::placed(&a);
    assert_eq!(pocket.len(), 1);
    let (f, p) = &pocket[0];
    let p = p.as_ref().unwrap();
    assert_eq!((p.lo, p.hi, p.width), (40., 80., 6.));
    (part, a.clone(), f.id.clone())
}

fn pocket_spec(a: &Analysis, id: &str, compound: bool) -> Spec {
    let x = planes(a, 0);
    let y = planes(a, 1);
    let face = |refs: &[(String, f64)], at: f64| {
        refs.iter()
            .find(|(_, v)| (v - at).abs() < 1e-6)
            .unwrap()
            .0
            .clone()
    };
    let mut dims = json!({
        "d:authored:start": {"between": [face(&x, 0.), face(&x, 40.)], "along": "x", "view": "plan"},
        format!("d:{id}/location_pocket.location.y"): {}
    });
    if compound {
        dims[format!("d:{id}/pocket_width.length")] = json!({});
    } else {
        dims["d:authored:length"] =
            json!({"between": [face(&x, 40.), face(&x, 80.)], "along": "x", "view": "plan"});
        dims["d:authored:width"] =
            json!({"between": [face(&y, 17.), face(&y, 23.)], "along": "y", "view": "plan"});
    }
    parse(json!({"dimension_source": "authored", "dimensions": dims, "views": {"plan": {}}}))
}

fn pocket_requirements(a: &Analysis, drawing: &draftwright::output::Drawing) -> Vec<String> {
    draftwright::lint::lint(a, drawing)
        .into_iter()
        .filter(|i| i.code.starts_with("pocket_requirement_"))
        .flat_map(|i| i.requirements.into_iter().map(|r| r.parameter))
        .collect()
}

#[test]
fn printed_start_and_compound_or_authored_length_fix_the_pocket_centre_without_pmi() {
    let (part, a, id) = pocket_fixture();
    let font = draftwright::text::Font::new(api::MONO.to_vec()).unwrap();
    for compound in [true, false] {
        let spec = pocket_spec(&a, &id, compound);
        let plan = model::plan_recovered(&a, &spec).unwrap();
        assert!(
            !plan
                .dimensions
                .iter()
                .any(|d| d.id == format!("d:{id}/location_pocket.location.x"))
        );
        let drawing = model::render(&part, &a, &plan, &font).unwrap();
        assert_eq!(
            pocket_requirements(&a, &drawing),
            if compound {
                vec![]
            } else {
                vec!["pocket_depth.length"]
            }
        );
        let findings = draftwright::lint::lint(&a, &drawing);
        assert!(
            !findings
                .iter()
                .any(|i| i.code == "authored_dimension_invalid")
        );
        assert!(
            !findings
                .iter()
                .flat_map(|i| &i.requirements)
                .any(|r| r.feature.starts_with("station_")),
            "local graph bookkeeping is not a repeated physical measurement"
        );
    }
}

#[test]
fn a_pocket_end_alone_or_length_alone_does_not_fix_its_centre() {
    let (part, a, id) = pocket_fixture();
    let font = draftwright::text::Font::new(api::MONO.to_vec()).unwrap();
    for compound in [true, false] {
        let spec = pocket_spec(&a, &id, compound);
        for remove in [
            "d:authored:start".to_string(),
            if compound {
                format!("d:{id}/pocket_width.length")
            } else {
                "d:authored:length".into()
            },
        ] {
            let mut missing = spec.clone();
            missing.dimensions.remove(&remove);
            let plan = model::plan_recovered(&a, &missing).unwrap();
            let drawing = model::render(&part, &a, &plan, &font).unwrap();
            assert!(
                pocket_requirements(&a, &drawing).contains(&"location_pocket.location.x".into()),
                "{compound}: removed {remove}"
            );
        }
    }
}

#[test]
fn reference_wrong_nominal_or_wrong_witnesses_do_not_locate_a_pocket() {
    let (part, a, id) = pocket_fixture();
    let font = draftwright::text::Font::new(api::MONO.to_vec()).unwrap();
    let spec = pocket_spec(&a, &id, false);
    for reference in ["d:authored:start", "d:authored:length"] {
        let mut s = spec.clone();
        s.dimensions.get_mut(reference).unwrap().style =
            Some(serde_json::from_value(json!("reference")).unwrap());
        let plan = model::plan_recovered(&a, &s).unwrap();
        let drawing = model::render(&part, &a, &plan, &font).unwrap();
        assert!(pocket_requirements(&a, &drawing).contains(&"location_pocket.location.x".into()));
    }
    let plan = model::plan_recovered(&a, &spec).unwrap();
    let drawing = model::render(&part, &a, &plan, &font).unwrap();
    let mut wrong = drawing.clone();
    let runs = wrong
        .annotations
        .iter()
        .find(|d| d.name == "d:authored:start")
        .unwrap()
        .runs
        .clone();
    for run in runs {
        wrong.text[run].text = "99 ±40".into();
    }
    assert!(pocket_requirements(&a, &wrong).contains(&"location_pocket.location.x".into()));
    let mut wrong = drawing;
    let item = wrong
        .sheet
        .items
        .iter_mut()
        .find(|d| d.name == "d:authored:start")
        .unwrap();
    for line in &mut item.lines {
        for p in line {
            p[0] += 2.;
        }
    }
    assert!(pocket_requirements(&a, &wrong).contains(&"location_pocket.location.x".into()));
}

#[test]
fn authored_axis_chain_locates_an_unpatterned_hole_without_pmi() {
    let (part, a) = model::analyse_native(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/parts/scattered_holes.step"),
    )
    .unwrap();
    let x = planes(&a, 0);
    let spec = parse(json!({"dimension_source":"authored", "dimensions": {
        "d:authored:start": {"between":[x[0].0, "axis:f:hole:f6"], "along":"x", "view":"plan"},
        "d:authored:link": {"between":["axis:f:hole:f6", "axis:f:hole:f7"], "along":"x", "view":"plan"}
    }}));
    let font = draftwright::text::Font::new(api::MONO.to_vec()).unwrap();
    for remove in [None, Some("d:authored:start"), Some("d:authored:link")] {
        let mut s = spec.clone();
        if let Some(id) = remove {
            s.dimensions.remove(id);
        }
        let plan = model::plan_recovered(&a, &s).unwrap();
        let drawing = model::render(&part, &a, &plan, &font).unwrap();
        let issues = draftwright::lint::lint(&a, &drawing);
        assert_eq!(
            issues
                .iter()
                .filter(|i| i.code == "feature_not_located")
                .flat_map(|i| &i.requirements)
                .any(|r| r.feature == "f:hole:f7" && r.parameter == "location.length.x"),
            remove.is_some(),
            "{remove:?}"
        );
        assert!(
            issues
                .iter()
                .filter(|i| i.code == "feature_not_located")
                .flat_map(|i| &i.requirements)
                .any(|r| r.feature == "f:hole:f7" && r.parameter == "location.length.y")
        );
    }
}

#[test]
fn an_engine_coordinate_uses_the_axis_instead_of_a_trimmed_face_fingerprint() {
    let (_, mut a) = model::analyse_native(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/parts/scattered_holes.step"),
    )
    .unwrap();
    // The STEP's axis is x=-71, 49 from x=-120. A trimmed bore's
    // fingerprint centre need not lie on that analytic axis (CTC-02/FTC-08/FTC-09).
    let f = a.features.iter_mut().find(|f| f.id == "f:hole:f6").unwrap();
    f.geometry.position[0] += 0.03;
    for (text, missing) in [("49", false), ("999 ±49", true)] {
        let mark = draftwright::lint::Mark {
            precision: None,
            units: Default::default(),
            name: "hole_schedule_test/x".into(),
            view: Some("v:plan".into()),
            text: text.into(),
            claims: vec![draftwright::output::Claim {
                feature: "f:hole:f6".into(),
                parameter: "location.length.x".into(),
            }],
        };
        let issues = draftwright::lint::check(&a, &[mark]);
        assert_eq!(
            issues
                .iter()
                .filter(|i| i.code == "feature_not_located")
                .flat_map(|i| &i.requirements)
                .any(|r| r.feature == "f:hole:f6" && r.parameter == "location.length.x"),
            missing
        );
        assert!(
            issues
                .iter()
                .filter(|i| i.code == "feature_not_located")
                .flat_map(|i| &i.requirements)
                .any(|r| r.feature == "f:hole:f6" && r.parameter == "location.length.y")
        );
    }
}

#[test]
fn a_pocket_midplane_never_locates_another_pocket_or_a_coincident_step_face() {
    let font = draftwright::text::Font::new(api::MONO.to_vec()).unwrap();
    for fixture in ["two_pockets.step", "two_pockets_step.step"] {
        let (part, a) = model::analyse_native(&location_fixture(fixture)).unwrap();
        let x = planes(&a, 0);
        let y = planes(&a, 1);
        let face = |refs: &[(String, f64)], at: f64| {
            refs.iter()
                .find(|(_, v)| (v - at).abs() < 1e-6)
                .unwrap()
                .0
                .clone()
        };
        let dims = json!({
            "d:authored:start": {"between": [face(&x, 0.), face(&x, 40.)], "along": "x", "view": "plan"},
            "d:authored:length": {"between": [face(&x, 40.), face(&x, 80.)], "along": "x", "view": "plan"},
            "d:authored:width": {"between": [face(&y, 17.), face(&y, 23.)], "along": "y", "view": "plan"},
            "d:authored:y1": {"between": [face(&y, 0.), face(&y, 17.)], "along": "y", "view": "plan"},
            "d:authored:len2": {"between": [face(&x, 50.), face(&x, 70.)], "along": "x", "view": "plan"},
            "d:authored:width2": {"between": [face(&y, 27.), face(&y, 33.)], "along": "y", "view": "plan"},
            "d:authored:y2": {"between": [face(&y, 0.), face(&y, 27.)], "along": "y", "view": "plan"}
        });
        let pockets = draftwright::lint::pockets::placed(&a);
        let p1 = &pockets
            .iter()
            .find(|(_, p)| p.as_ref().is_ok_and(|p| (p.lo - 40.).abs() < 1e-6))
            .unwrap()
            .0
            .id;
        let p2 = &pockets
            .iter()
            .find(|(_, p)| p.as_ref().is_ok_and(|p| (p.lo - 50.).abs() < 1e-6))
            .unwrap()
            .0
            .id;
        for removed in [None, Some("d:authored:length"), Some("d:authored:start")] {
            let mut spec = parse(
                json!({"dimension_source":"authored", "dimensions":dims, "views":{"plan":{}}}),
            );
            if let Some(id) = removed {
                spec.dimensions.remove(id);
            }
            let plan = model::plan_recovered(&a, &spec).unwrap();
            let drawing = model::render(&part, &a, &plan, &font).unwrap();
            let issues = draftwright::lint::lint(&a, &drawing);
            let missing = |id: &str| {
                issues.iter().any(|i| {
                    i.code == "pocket_requirement_missing"
                        && i.requirements
                            .iter()
                            .any(|r| r.feature == id && r.parameter == "location_pocket.location.x")
                })
            };
            assert!(
                missing(p2),
                "{fixture}, removed {removed:?}: P2 has no start"
            );
            assert_eq!(
                missing(p1),
                removed.is_some(),
                "{fixture}, removed {removed:?}"
            );
            if fixture == "two_pockets_step.step" {
                let step_faces: Vec<_> = a
                    .face_attachments
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| {
                        f.axis == Some(0)
                            && f.bounds.is_some_and(|b| {
                                (b[0] - 60.).abs() < 1e-6 && (b[3] - 60.).abs() < 1e-6
                            })
                    })
                    .map(|(i, _)| format!("face:{i}"))
                    .collect();
                assert!(!step_faces.is_empty());
                assert!(
                    issues.iter().any(|i| i.code == "feature_not_located"
                        && i.requirements
                            .iter()
                            .any(|r| step_faces.contains(&r.feature)
                                && r.parameter == "location.length.x")),
                    "the actual step at 60 must remain undimensioned: {issues:?}"
                );
            }
        }
    }
}

#[test]
fn removing_engine_ink_without_replanning_exposes_missing_geometry() {
    let font = draftwright::text::Font::new(api::MONO.to_vec()).unwrap();
    let (pocket, a, _) = pocket_fixture();
    for (part, a) in [plate(), (pocket, a)] {
        let plan = model::plan_recovered(&a, &Spec::default()).unwrap();
        for removed in plan
            .dimensions
            .iter()
            .filter(|d| !d.reference && d.placed.is_some())
        {
            let mut mutation = plan.clone();
            mutation.dimensions.retain(|d| d.id != removed.id);
            let drawing = model::render(&part, &a, &mutation, &font).unwrap();
            let issues = draftwright::lint::lint(&a, &drawing);
            assert!(
                issues.iter().any(|i| (i.code.contains("missing")
                    || i.code == "feature_not_located")
                    && i.requirements.iter().any(|r| removed
                        .measurements
                        .iter()
                        .any(|m| m.feature == r.feature && m.parameter == r.parameter))),
                "removed {} must expose its own geometric role: {issues:?}",
                removed.id
            );
        }
    }
}

#[test]
fn another_pockets_half_length_is_not_a_dimension_between_this_pockets_faces() {
    let (part, a) = model::analyse_native(&location_fixture("two_pockets_sizes.step")).unwrap();
    let pockets = draftwright::lint::pockets::placed(&a);
    let first = pockets
        .iter()
        .find(|(_, p)| p.as_ref().is_ok_and(|p| (p.lo - 40.).abs() < 1e-6))
        .unwrap()
        .0;
    let second = pockets
        .iter()
        .find(|(_, p)| p.as_ref().is_ok_and(|p| (p.lo - 60.).abs() < 1e-6))
        .unwrap()
        .0;
    let refs = planes(&a, 0);
    let face = |owner: Option<&draftwright::bridge::Feature>, at: f64| {
        refs.iter()
            .find(|(key, v)| {
                (v - at).abs() < 1e-6
                    && owner.is_none_or(|f| {
                        a.dimension_reference_face(key, 0)
                            .is_some_and(|i| f.faces.contains(&i))
                    })
            })
            .unwrap()
            .0
            .clone()
    };
    let spec = parse(
        json!({"dimension_source":"authored", "views":{"plan":{}}, "dimensions":{
            "d:authored:start":{"between":[face(None,0.),face(Some(first),40.)],"along":"x","view":"plan"},
            "d:authored:length":{"between":[face(Some(first),40.),face(Some(first),80.)],"along":"x","view":"plan"},
            format!("d:{}/location_pocket.location.x",second.id):{}
        }}),
    );
    let plan = model::plan_recovered(&a, &spec).unwrap();
    let font = draftwright::text::Font::new(api::MONO.to_vec()).unwrap();
    let drawing = model::render(&part, &a, &plan, &font).unwrap();
    let issues = draftwright::lint::lint(&a, &drawing);
    let missing = |id: &str| {
        issues.iter().any(|i| {
            i.code == "pocket_requirement_missing"
                && i.requirements
                    .iter()
                    .any(|r| r.feature == id && r.parameter == "pocket_length.length")
        })
    };
    assert!(
        !missing(&first.id),
        "the first pocket has its printed 40 length"
    );
    assert!(
        missing(&second.id),
        "the second pocket's 20 is not the first pocket's half interval"
    );
}

#[test]
fn a_slot_end_cylinder_does_not_alias_the_slots_centre() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/steerability");
    let (_, a) = model::analyse_native_bytes(
        "perforated-plate.step.gz",
        &std::fs::read(dir.join("perforated-plate.step.gz")).unwrap(),
    )
    .unwrap();
    let original: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("perforated-plate.spec.json")).unwrap())
            .unwrap();
    let end = original["dimensions"]["d:authored:slot_y"]["between"][1]
        .as_str()
        .unwrap();
    let left = planes(&a, 0)[0].0.clone();
    let s = parse(
        json!({"dimension_source":"authored", "dimensions":{"d:authored:end":{"between":[left,end],"along":"x","view":"plan"}}}),
    );
    let p = model::plan_recovered(&a, &s).unwrap();
    let d = p
        .dimensions
        .iter()
        .find(|d| d.id == "d:authored:end")
        .unwrap();
    assert!(d.placed.is_some());
    let Reference::Vertex { point, .. } = a.dimension_reference("axis:f:slot:f19").unwrap() else {
        panic!("slot centre point");
    };
    assert!((d.value - (point[0] - a.envelope[0][0]).abs()).abs() > 1e-5);
    assert!(
        !d.measurements
            .iter()
            .any(|m| m.feature == "f:slot:f19" && m.parameter == "location.length.x")
    );
}

#[test]
fn repeated_sizes_require_matching_effective_tolerances_and_fits() {
    let (_, a) = plate();
    let mut s = authored(&a);
    s.dimension_source = model::DimensionSource::Auto;
    assert!(
        model::plan_recovered(&a, &s)
            .unwrap_err()
            .message
            .contains("contradicts")
    );
    s.sheet.title.insert("tolerance".into(), "±0.2".into());
    assert!(
        model::plan_recovered(&a, &s)
            .unwrap_err()
            .message
            .contains("contradicts")
    );
    s.sheet.title.insert("tolerance".into(), "±0.10".into());
    let p = model::plan_recovered(&a, &s).unwrap();
    assert!(p.problems.iter().any(|p| p.code == "duplicate_measurement"));
    assert!(
        p.dimensions
            .iter()
            .any(|d| d.id == "d:authored:width" && d.placed.is_some())
    );
    s.dimensions.insert(
        "d:envelope/width.length".into(),
        serde_json::from_value(json!({"fit":"H7"})).unwrap(),
    );
    assert!(
        model::plan_recovered(&a, &s)
            .unwrap_err()
            .message
            .contains("contradicts")
    );
    s.dimensions.get_mut("d:authored:width").unwrap().tolerance = None;
    s.dimensions.get_mut("d:authored:width").unwrap().fit = Some("H7".into());
    let p = model::plan_recovered(&a, &s).unwrap();
    assert!(p.problems.iter().any(|p| p.code == "duplicate_measurement"));
    assert!(
        p.dimensions
            .iter()
            .any(|d| d.id == "d:authored:width" && d.label.contains("H7") && d.placed.is_some())
    );
}

fn inclined_bracket() -> (draftwright::haecceity::Part, Analysis, Spec) {
    let (part, a) = model::analyse_native(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/steerability/angle-bracket.step.gz"),
    )
    .unwrap();
    let s = parse(json!({"dimensions": {
        "d:authored:base_length": {
            "between": [
                "vertex:v1:049dd438c368093c721cb00f6e0da6f9f4050667018b09e58937a97807fd6db6",
                "vertex:v1:945c5e8378855c5e64a61f86124370400d2f826721eaea333bd2aba83c29cd7d"
            ],
            "along": "x", "view": "front"
        },
        "d:authored:flange": {
            "between": ["axis:f:hole:f9", "edge:v1:d8f3565f8d7d9652901a4471ea935e2238a60c080fb95877e8b1378455edcec5"],
            "along": "true", "view": "front"
        },
        "d:authored:across": {
            "between": ["axis:f:hole:f9", "face:v1:8c6179ca9c5faa7487b11e02aef7f2f765f7e2c34ffc667b925b07b9c2b6a70d"],
            "along": "y", "view": "side"
        }
    }}));
    (part, a, s)
}

fn bracket_missing(a: &Analysis, marks: &[draftwright::lint::Mark]) -> bool {
    draftwright::lint::check(a, marks)
        .iter()
        .any(|i| i.code == "feature_not_located" && i.subjects.iter().any(|s| s == "f:hole:f9"))
}

#[test]
fn inclined_authored_dimensions_locate_the_piercing_point() {
    let (part, a, s) = inclined_bracket();
    let p = model::plan_recovered(&a, &s).unwrap();
    let font = draftwright::text::Font::new(api::MONO.to_vec()).unwrap();
    let drawing = model::render(&part, &a, &p, &font).unwrap();
    let marks = draftwright::lint::marks(&drawing);
    for id in ["d:authored:flange", "d:authored:across"] {
        let d = p.dimensions.iter().find(|d| d.id == id).unwrap();
        assert!((d.value - 25.).abs() < 1e-6);
        assert!(d.placed.is_some());
    }
    assert!(
        !draftwright::lint::check(&a, &marks)
            .iter()
            .any(|i| i.code == "authored_dimension_invalid")
    );
    assert!(
        !bracket_missing(&a, &marks),
        "two independent 25 mm dimensions must locate the inclined axis"
    );
    assert!(
        !p.problems
            .iter()
            .any(|i| i.code == "feature_not_dimensioned" && i.subjects == ["f:hole:f9"]),
        "a stated location needs no square-on view"
    );
    assert!(
        p.views
            .iter()
            .all(|v| ["v:front", "v:plan", "v:side", "v:iso"].contains(&v.id.as_str()))
    );

    // Each direction is necessary. Reference ink and a false leading nominal grant no credit.
    for id in ["d:authored:flange", "d:authored:across"] {
        let mut altered = marks.clone();
        altered.retain(|m| m.name != id);
        assert!(bracket_missing(&a, &altered), "missing {id}");
        for text in ["(25)", "999 ±25"] {
            let mut altered = marks.clone();
            altered.iter_mut().find(|m| m.name == id).unwrap().text = text.into();
            assert!(bracket_missing(&a, &altered), "{id}: {text}");
        }
        let mut partial = s.clone();
        partial.dimensions.remove(id);
        let automatic = model::plan_recovered(&a, &partial).unwrap();
        assert!(
            automatic.views.iter().any(|v| v.id == "v:aux:f:hole:f9"),
            "an incomplete authored location can use an auxiliary view"
        );
        partial
            .views
            .entry("aux:f:hole:f9".into())
            .or_default()
            .omit = true;
        let partial = model::plan_recovered(&a, &partial).unwrap();
        assert!(
            partial
                .problems
                .iter()
                .any(|i| i.code == "feature_not_dimensioned" && i.subjects == ["f:hole:f9"])
        );
    }
    // Two copies of the across constraint still leave the along-flange freedom.
    let mut parallel = marks.clone();
    let across = parallel
        .iter()
        .find(|m| m.name == "d:authored:across")
        .unwrap()
        .clone();
    *parallel
        .iter_mut()
        .find(|m| m.name == "d:authored:flange")
        .unwrap() = across;
    assert!(bracket_missing(&a, &parallel));
    let mut wrong = marks.clone();
    for c in &mut wrong
        .iter_mut()
        .find(|m| m.name == "d:authored:flange")
        .unwrap()
        .claims
    {
        if c.feature.starts_with("geometry:") {
            c.parameter = "linear.z".into();
        }
    }
    assert!(bracket_missing(&a, &wrong));

    // A truthful value with detached witnesses or an incompatible view cannot locate it.
    let mut detached = drawing.clone();
    let ink = detached
        .sheet
        .items
        .iter_mut()
        .find(|i| i.name == "d:authored:flange")
        .unwrap();
    for line in &mut ink.lines {
        for point in line {
            point[0] += 4.;
        }
    }
    assert!(bracket_missing(&a, &draftwright::lint::marks(&detached)));
    let mut wrong_view = marks.clone();
    wrong_view
        .iter_mut()
        .find(|m| m.name == "d:authored:flange")
        .unwrap()
        .view = Some("v:plan".into());
    assert!(bracket_missing(&a, &wrong_view));
    assert!(
        !p.dimensions
            .iter()
            .find(|d| d.id == "d:f:hole:f9/bore.diameter")
            .unwrap()
            .basis
            .contains("it is not located")
    );

    // Stable cylinder-face aliases and reversed references carry the same geometry.
    let mut aliases = s.clone();
    let cylinder = cylinder_face(&a, "f:hole:f9");
    for id in ["d:authored:flange", "d:authored:across"] {
        let d = aliases.dimensions.get_mut(id).unwrap();
        let refs = d.between.as_mut().unwrap();
        refs[0] = format!("axis:{cylinder}");
        refs.reverse();
    }
    let aliased = model::plan_recovered(&a, &aliases).unwrap();
    assert!(aliased.views.iter().all(|v| v.auxiliary.is_none()));
    let aliased = model::render(&part, &a, &aliased, &font).unwrap();
    assert!(!bracket_missing(&a, &draftwright::lint::marks(&aliased)));

    // Location evidence must not clear a warning about an unreadable bore size/depth.
    let mut missing_depth = a.clone();
    let hole = missing_depth
        .features
        .iter_mut()
        .find(|f| f.id == "f:hole:f9")
        .unwrap();
    hole.parameters.insert("bottom".into(), json!("flat"));
    hole.parameters.remove("depth");
    let unreadable = model::plan_recovered(&missing_depth, &s).unwrap();
    assert!(
        unreadable
            .problems
            .iter()
            .any(|p| p.code == "feature_not_dimensioned"
                && p.subjects == ["f:hole:f9"]
                && p.message.contains("blind and has no depth")),
        "a stated location does not state the missing blind depth"
    );
    let unreadable = model::render(&part, &missing_depth, &unreadable, &font).unwrap();
    assert!(!bracket_missing(
        &missing_depth,
        &draftwright::lint::marks(&unreadable)
    ));
}

fn suggested_inclined_dimensions(fix: &str) -> serde_json::Map<String, serde_json::Value> {
    fn key(description: &str) -> &str {
        description
            .strip_suffix(')')
            .and_then(|s| s.rsplit_once(" (").map(|(_, key)| key))
            .unwrap_or(description)
    }
    let mut dimensions = serde_json::Map::new();
    for (i, (start, _)) in fix.match_indices(" from the hole's axis").enumerate() {
        let route = &fix[start + " from ".len()..];
        let (axis, route) = route.split_once(" to ").unwrap();
        let (anchor, route) = route.split_once(" with along: ").unwrap();
        let (along, route) = route.split_once(" in the ").unwrap();
        let view = route.split_whitespace().next().unwrap();
        dimensions.insert(
            format!("d:authored:suggested{i}"),
            json!({
                "between": [key(axis), key(anchor)], "along": along, "view": view
            }),
        );
    }
    assert_eq!(dimensions.len(), 2);
    dimensions
}

fn with_auxiliary_omitted(mut spec: Spec) -> Spec {
    spec.views.entry("aux:f:hole:f9".into()).or_default().omit = true;
    spec
}

#[test]
fn inclined_location_finding_names_reachable_authored_dimensions() {
    let (part, a, _) = inclined_bracket();
    let p = model::plan_recovered(&a, &with_auxiliary_omitted(Spec::default())).unwrap();
    let font = draftwright::text::Font::new(api::MONO.to_vec()).unwrap();
    let drawing = model::render(&part, &a, &p, &font).unwrap();
    let marks = draftwright::lint::marks(&drawing);
    assert!(bracket_missing(&a, &marks));
    let issues = draftwright::lint::check(&a, &marks);
    let issue = issues
        .iter()
        .find(|i| i.code == "feature_not_located" && i.subjects.iter().any(|s| s == "f:hole:f9"))
        .unwrap();
    let fix = issue.fix.as_deref().unwrap();
    assert!(
        fix.contains("axis:f:hole:f9")
            && fix.contains("front")
            && fix.contains("side")
            && fix.contains("along"),
        "reachable fix: {fix}"
    );
    assert!(!fix.contains("view that looks along it"));
    assert!(
        !issue
            .requirements
            .iter()
            .any(|r| r.feature == "f:hole:f9" && r.parameter == "location.length.z")
    );

    // The references and routes named in the finding are executable today.
    let dimensions = suggested_inclined_dimensions(fix);
    let suggested = model::plan_recovered(
        &a,
        &with_auxiliary_omitted(parse(json!({"dimensions": dimensions}))),
    )
    .unwrap();
    assert!(
        !suggested
            .problems
            .iter()
            .any(|p| p.code == "dimension_line_crossing"),
        "{fix}"
    );
    let suggested = model::render(&part, &a, &suggested, &font).unwrap();
    assert!(!bracket_missing(&a, &draftwright::lint::marks(&suggested)));
    assert!(
        fix.contains("stock edge") && fix.contains("back stock face"),
        "{fix}"
    );

    // Once the printed base length locates the foot, use the local flange route.
    let (_, _, mut base) = inclined_bracket();
    base.dimensions
        .retain(|id, _| id == "d:authored:base_length");
    let mut base = with_auxiliary_omitted(base);
    let base_plan = model::plan_recovered(&a, &base).unwrap();
    let base_drawing = model::render(&part, &a, &base_plan, &font).unwrap();
    let issues = draftwright::lint::lint(&a, &base_drawing);
    let fix = issues
        .iter()
        .find(|i| i.code == "feature_not_located" && i.subjects == ["f:hole:f9"])
        .unwrap()
        .fix
        .as_deref()
        .unwrap();
    assert!(
        fix.contains("25 from the hole's axis") && fix.contains("flange's foot edge"),
        "{fix}"
    );
    base.dimensions
        .extend(parse(json!({"dimensions": suggested_inclined_dimensions(fix)})).dimensions);
    let p = model::plan_recovered(&a, &base).unwrap();
    assert!(
        !p.problems
            .iter()
            .any(|p| p.code == "dimension_line_crossing"),
        "{fix}"
    );
    let drawing = model::render(&part, &a, &p, &font).unwrap();
    assert!(!bracket_missing(&a, &draftwright::lint::marks(&drawing)));

    // These geometric refusals remain correct; neither defines a z station.
    let base = planes(&a, 2).first().unwrap().0.clone();
    for (along, why) in [
        ("z", "no unique z station"),
        ("true", "Intersecting or unsupported supports"),
    ] {
        let s = parse(
            json!({"dimensions":{"d:authored:base":{"between":["axis:f:hole:f9",base],"along":along,"view":"front"}}}),
        );
        assert!(
            model::plan_recovered(&a, &s)
                .unwrap_err()
                .message
                .contains(why)
        );
    }
    // Main already admits the legacy note role, but refuses to draw its unanchored note.
    let s = parse(
        json!({"features":{"f:hole:f9":{"note":"25 from base", "note_satisfies":["location.length.z"]}}}),
    );
    let noted = model::plan_recovered(&a, &with_auxiliary_omitted(s)).unwrap();
    assert!(noted.problems.iter().any(
        |p| p.code == "pmi_not_lowered" && p.message.contains("no proven site for its leader")
    ));
    let noted = model::render(&part, &a, &noted, &font).unwrap();
    assert!(bracket_missing(&a, &draftwright::lint::marks(&noted)));
    let s = parse(
        json!({"features":{"f:hole:f9":{"note":"25 from base", "note_satisfies":["location.piercing_point"]}}}),
    );
    assert!(
        model::plan(&a, &s)
            .unwrap_err()
            .message
            .contains("not a measurement role")
    );
}

#[test]
fn inclined_location_requires_the_printed_route_to_its_anchor() {
    let (part, a, mut s) = inclined_bracket();
    s.dimensions.remove("d:authored:base_length");
    let p = model::plan_recovered(&a, &with_auxiliary_omitted(s)).unwrap();
    let font = draftwright::text::Font::new(api::MONO.to_vec()).unwrap();
    let drawing = model::render(&part, &a, &p, &font).unwrap();
    let issues = draftwright::lint::lint(&a, &drawing);
    let missing = issues
        .iter()
        .find(|i| i.code == "feature_not_located" && i.subjects == ["f:hole:f9"])
        .expect("the flange foot has no printed route to a root");
    let fix = missing.fix.as_deref().unwrap();
    let (replacement, keep) = fix.split_once(" Or ").expect(fix);
    assert!(replacement.starts_with("Either "), "{fix}");
    assert!(
        replacement.contains("left stock edge") && replacement.contains("back stock face"),
        "{fix}"
    );
    assert!(
        keep.contains("keep the current authored dimensions")
            && keep.contains("flange's foot edge")
            && keep.contains("drawing datum"),
        "{fix}"
    );
    assert!(
        p.problems
            .iter()
            .any(|p| p.code == "feature_not_dimensioned" && p.subjects == ["f:hole:f9"])
    );
    compound_bore_uses_its_stock_edges_as_roots();
}

#[test]
fn inclined_planner_warning_offers_the_drawings_authored_route() {
    let (part, a, _) = inclined_bracket();
    let p = model::plan_recovered(&a, &with_auxiliary_omitted(Spec::default())).unwrap();
    let font = draftwright::text::Font::new(api::MONO.to_vec()).unwrap();
    let drawing = model::render(&part, &a, &p, &font).unwrap();
    let issues = draftwright::lint::lint(&a, &drawing);
    let issue = issues
        .iter()
        .find(|i| i.code == "feature_not_located" && i.subjects == ["f:hole:f9"])
        .unwrap();
    let warning = p
        .problems
        .iter()
        .find(|p| p.code == "feature_not_dimensioned" && p.subjects == ["f:hole:f9"])
        .unwrap();
    // The planner's public message uses the same advice, without machine handles.
    let wire = serde_json::to_value(issue).unwrap();
    let fix = wire["fix"].as_str().unwrap();
    let plain = wire["fix_description"].as_str().unwrap();
    assert!(fix.contains("axis:f:hole:f9") && fix.contains("face:v1:"));
    assert!(!plain.contains("axis:") && !plain.contains("face:v1:"));
    assert!(
        warning.message.ends_with(plain),
        "{} vs {fix}",
        warning.message
    );
    assert!(warning.message.contains("along: true"));
    assert!(warning.message.contains("front view"));
    assert!(warning.message.contains("side view"));
}

fn cgb217() -> Option<(std::sync::Arc<draftwright::haecceity::Part>, Analysis)> {
    let path = corpus::dir()?.join("cadgenbench_inputs/cgb217.step.gz");
    Some(crate::cache::native(&path))
}

/// #605: f23's bore keeps the established one-decimal text on its unchanged model-ink run.
/// Its printed diameter states the measured value at the default precision, or a
/// `nominal_rounded` problem names the rounding.
#[test]
fn cgb217_retained_one_decimal_bore_reports_its_rounding() {
    let Some((_, a)) = cgb217() else { return };
    let p = crate::cache::default_plan(&a, true);
    let id = "d:f:hole:f23/bore.diameter";
    let d = p.dimensions.iter().find(|d| d.id == id).expect("f23 bore");
    let m = d
        .measurements
        .iter()
        .find(|m| m.parameter == "bore.diameter")
        .unwrap();
    let exact = draftwright::dims::fmt(m.value);
    let printed: Vec<&str> = d
        .label
        .split(|c: char| !c.is_ascii_digit() && c != '.')
        .filter(|t| t.contains('.') && t.parse::<f64>().is_ok_and(|v| (v - m.value).abs() < 0.5))
        .collect();
    assert_eq!(printed.len(), 1, "{}", d.label);
    let named = p.problems.iter().any(|q| {
        q.code == "nominal_rounded"
            && q.subjects.iter().any(|s| s == id)
            && q.message.contains(printed[0])
    });
    assert!(
        printed[0] == exact || named,
        "{} prints {} for {}: no nominal_rounded names it",
        d.label,
        printed[0],
        m.value
    );
}

const COMPOUND_HOLES: [&str; 3] = ["f:hole:f26", "f:hole:f28", "f:hole:f41"];

fn assert_automatic_auxiliary_witnesses(
    part: &str,
    plan: &model::Plan,
    drawing: &draftwright::output::Drawing,
) {
    use draftwright::output::{Curve, Kind};

    let distance = |point: [f64; 2], [from, to]: [[f64; 2]; 2]| {
        let [x, y] = [to[0] - from[0], to[1] - from[1]];
        let [u, v] = [point[0] - from[0], point[1] - from[1]];
        let length_squared = x * x + y * y;
        let t = if length_squared > 0. {
            ((u * x + v * y) / length_squared).clamp(0., 1.)
        } else {
            0.
        };
        (u - t * x).hypot(v - t * y)
    };
    for view in plan
        .views
        .iter()
        .filter(|v| v.auxiliary.is_some() && v.basis.starts_with("automatic auxiliary projection"))
    {
        let ink = drawing
            .sheet
            .views
            .iter()
            .find(|v| v.name == view.id)
            .unwrap();
        let edges: Vec<_> = ink
            .edges
            .iter()
            .flat_map(|curve| {
                let n = if matches!(curve, Curve::Line(..)) {
                    1
                } else {
                    128
                };
                (0..n).map(move |i| {
                    [
                        curve.at(i as f64 / n as f64),
                        curve.at((i + 1) as f64 / n as f64),
                    ]
                })
            })
            .collect();
        let prefix = format!("ink:{}:", view.id);
        let centrelines = drawing
            .sheet
            .items
            .iter()
            .filter(|item| item.kind == Kind::Centreline && item.name.starts_with(&prefix))
            .flat_map(|item| item.lines.iter().copied())
            .collect::<Vec<_>>();
        for dimension in plan.dimensions.iter().filter(|d| {
            d.view == view.id
                && d.placed.is_some()
                && matches!(d.kind.as_str(), "linear" | "angular")
        }) {
            let drawn = drawing
                .sheet
                .items
                .iter()
                .find(|item| item.name == dimension.id)
                .unwrap();
            let [first, second, ..] = drawn.lines.as_slice() else {
                panic!("{part}: missing extension lines for {}", dimension.id);
            };
            // The extension strokes leave the standard 1 mm gap at their
            // measured feet. Check the points on the far side of that gap.
            for &[start, end] in [first, second] {
                let delta = [end[0] - start[0], end[1] - start[1]];
                let length = delta[0].hypot(delta[1]);
                let foot = std::array::from_fn(|k| start[k] - delta[k] / length);
                // The shared CGB217 profile must show both bosses' ends;
                // a coaxial hole's centreline alone cannot prove their heights.
                let centres = if view.id == "v:aux:f:boss:f51/edge" {
                    &[]
                } else {
                    centrelines.as_slice()
                };
                assert!(
                    edges
                        .iter()
                        .chain(centres)
                        .any(|&line| distance(foot, line) <= 0.05),
                    "{part}, {}: {} witness at {foot:?} has no drawn support",
                    view.id,
                    dimension.id
                );
            }
        }
    }
}

#[test]
fn inclined_planner_warning_names_each_holes_anchors() {
    use draftwright::haecceity::brep::Arc;

    let Some((part, a)) = cgb217() else { return };
    let p = crate::cache::default_plan(&a, true);
    let font = draftwright::text::Font::new(api::MONO.to_vec()).unwrap();
    let drawing = model::render(&part, &a, &p, &font).unwrap();
    let lint = draftwright::lint::lint(&a, &drawing);
    let view_id = "v:aux:f:hole:f26";
    let view = p
        .views
        .iter()
        .find(|v| v.id == view_id)
        .expect("shared bore view");
    let aux = view.auxiliary.as_ref().unwrap();
    assert_eq!(aux.label, "C");
    assert_eq!(aux.members, ["f:hole:f28"]);
    let camera = draftwright::haecceity::hlr::View::new(view.direction, view.up).unwrap();
    let ink = drawing
        .sheet
        .views
        .iter()
        .find(|v| v.name == view_id)
        .unwrap();
    for id in &COMPOUND_HOLES[..2] {
        let feature = a.features.iter().find(|f| &f.id == id).unwrap();
        let Reference::Edge { ends, .. } = a.dimension_reference(&format!("axis:{id}")).unwrap()
        else {
            panic!("missing axis for {id}");
        };
        let projected = camera.map(ends[0]);
        let at: [f64; 2] = std::array::from_fn(|k| {
            view.at[k] + view.scale * (projected[k] - (aux.bounds[k] + aux.bounds[k + 2]) / 2.)
        });
        assert!(
            ink.edges
                .iter()
                .any(|edge| matches!(edge, draftwright::output::Curve::Conic {
            centre, radii, t0, t1, ..
        } if (centre[0] - at[0]).hypot(centre[1] - at[1]) < 0.01
            && radii.iter().all(|r| (r - 4.25 * view.scale).abs() < 0.01)
            && ((t1 - t0).abs() - std::f64::consts::TAU).abs() < 1e-5)),
            "{id}: true bore rim missing"
        );
        assert!(p.dimensions.iter().any(|d| {
            d.view == view_id
                && d.placed.is_some()
                && d.measurements
                    .iter()
                    .any(|m| m.feature == feature.id && m.parameter == "bore.diameter")
        }));
        assert!(
            !p.problems
                .iter()
                .any(|i| i.code == "feature_not_dimensioned" && i.subjects == [*id])
        );
        assert!(
            !lint
                .iter()
                .any(|i| i.code == "feature_not_located" && i.subjects == [*id])
        );
    }
    for (id, role) in [
        ("f:boss:f51", "boss_height.length"),
        ("f:boss:f52", "boss_height.length"),
        ("f:hole:f41", "bore.diameter"),
    ] {
        let drawn = p.dimensions.iter().any(|d| {
            d.view.starts_with("v:aux:")
                && d.placed.is_some()
                && d.measurements
                    .iter()
                    .any(|m| m.feature == id && m.parameter == role)
        });
        let reported = p
            .problems
            .iter()
            .any(|i| i.code == "auxiliary_unplaceable" && i.subjects.iter().any(|s| s == id));
        assert!(
            drawn || reported,
            "{id}: no auxiliary dimension or unplaceable finding"
        );
    }
    assert_automatic_auxiliary_witnesses("cgb217", &p, &drawing);
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for path in [
        fixtures.join("parts/corner-cuts.step.gz"),
        fixtures.join("pmi/step/assembly_plate_pin.step.gz"),
        fixtures.join("pmi/step/hw_assembly_plate_pin_intent.step.gz"),
        fixtures.join("steerability/angle-bracket.step.gz"),
        fixtures.join("pmi/specify-main-angle-bracket.step.gz"),
        corpus::dir().unwrap().join("mfcadpp/10096.step"),
    ] {
        let (part, analysis) = crate::cache::native(&path);
        let plan = crate::cache::default_plan(&analysis, true);
        let drawing = model::render(&part, &analysis, &plan, &font).unwrap();
        assert!(plan.views.iter().any(|v| v.auxiliary.is_some()), "{path:?}");
        assert_automatic_auxiliary_witnesses(path.to_str().unwrap(), &plan, &drawing);
    }

    let mut omitted = Spec::default();
    for id in COMPOUND_HOLES {
        omitted.views.entry(format!("aux:{id}")).or_default().omit = true;
    }
    let p = model::plan_recovered(&a, &omitted).unwrap();
    let drawing = model::render(&part, &a, &p, &font).unwrap();
    let lint = draftwright::lint::lint(&a, &drawing);
    for id in COMPOUND_HOLES {
        let issue = lint
            .iter()
            .find(|i| i.code == "feature_not_located" && i.subjects == [id])
            .unwrap_or_else(|| panic!("missing lint for {id}"));
        let warning = p
            .problems
            .iter()
            .find(|p| p.code == "feature_not_dimensioned" && p.subjects == [id])
            .unwrap_or_else(|| panic!("missing warning for {id}"));
        let wire = serde_json::to_value(issue).unwrap();
        let plain = wire["fix_description"].as_str().unwrap();
        assert!(
            warning.message.ends_with(plain),
            "{id}: {} vs {plain}",
            warning.message
        );
        assert_eq!(
            plain.matches("from the hole's axis to ").count(),
            2,
            "{id}: {plain}"
        );
        assert!(!plain.contains(":v1:"), "{id}: {plain}");
        let fix = issue.fix.as_deref().unwrap();
        for dimension in suggested_inclined_dimensions(fix).into_values() {
            let key = dimension["between"][1].as_str().unwrap();
            match a.dimension_reference(key).unwrap() {
                Reference::Edge { membership, .. } => {
                    let [first, second] = membership.faces.as_slice() else {
                        panic!("{id}: {key} has no two-face corner");
                    };
                    assert!(
                        matches!(part.arc(*first, *second), Some(Arc::Convex | Arc::Concave)),
                        "{id}: suggestion uses tangent or silhouette edge {key}: {fix}"
                    );
                }
                Reference::Plane { .. } => {}
                _ => panic!("{id}: {key} is not a plane or a sharp edge"),
            }
        }
    }
}

#[test]
fn inclined_and_ordinary_holes_keep_separate_fix_text() {
    let (_, a, _) = inclined_bracket();
    let ordinary_fix =
        "Locate each hole from a datum along each axis named, in the view that looks along it.";
    let issues = draftwright::lint::check(&a, &[]);
    let ordinary = issues
        .iter()
        .find(|i| i.code == "feature_not_located" && i.subjects == ["f:hole:f6"])
        .expect("the ordinary hole retains its own finding");
    assert_eq!(ordinary.fix.as_deref(), Some(ordinary_fix));
    let inclined = issues
        .iter()
        .find(|i| i.code == "feature_not_located" && i.subjects == ["f:hole:f9"])
        .unwrap();
    assert_ne!(ordinary.id, inclined.id);
}

fn compound_bore_uses_its_stock_edges_as_roots() {
    let (part, a) = model::analyse_native(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/parts/corner-cuts.step.gz"),
    )
    .unwrap();
    let s = parse(json!({"dimensions":{
        "d:authored:front": {"between":["axis:f:hole:f10","edge:v1:15e77305f96b4fc87ddfd183e2c879eeb7217a190fb18766ac64ef90aed5260e"],
            "along":"true","view":"front"},
        "d:authored:plan": {"between":["axis:f:hole:f10","edge:v1:4ac53404350cf08499733b7fca810dac9a6f6d7a4bd94f99a3358290cb6cbed8"],
            "along":"true","view":"plan"}
    }}));
    let p = model::plan_recovered(&a, &s).unwrap();
    for (id, value) in [("d:authored:front", 3.283), ("d:authored:plan", 44.901)] {
        let d = p.dimensions.iter().find(|d| d.id == id).unwrap();
        assert!(d.placed.is_some());
        assert!((d.value - value).abs() < 0.0005);
    }
    let font = draftwright::text::Font::new(api::MONO.to_vec()).unwrap();
    let drawing = model::render(&part, &a, &p, &font).unwrap();
    // The front anchor is at the left/top stock intersection and the plan anchor
    // at the left/back intersection. Both transverse projections use only roots.
    assert!(
        !draftwright::lint::lint(&a, &drawing)
            .iter()
            .any(|i| i.code == "feature_not_located" && i.subjects.contains(&"f:hole:f10".into()))
    );
    assert!(
        !p.problems
            .iter()
            .any(|p| p.code == "feature_not_dimensioned" && p.subjects == ["f:hole:f10"])
    );
}
