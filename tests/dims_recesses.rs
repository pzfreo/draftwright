//! Section recess dimensions (`src/dims/recesses.rs`): pockets, hexagonal pockets, circular
//! seats and open channels on the sampled sheets' parts, with the features draftwright's own
//! recogniser found for them (`tests/fixtures/recognition/sheets/`), checked against the labels
//! draftwright prints for them (`tests/fixtures/sheets/`): what each states, in which view, and
//! that it is drawn. The item-by-item comparison with draftwright's sheets is
//! `tests/dimensions.rs`; blind slots, and the pockets beside them on other corpus parts, are in
//! `tests/dims_slots.rs`; a cylindrical mouth, an edge-open pocket and a pocket on the box are the
//! module's unit tests.

#[path = "common/corpus.rs"]
mod corpus;
#[path = "common/facts.rs"]
mod facts;

use std::io::Read as _;
use std::path::Path;

use draftwright::model::{self, Analysis, Plan, Spec};

fn analysed(corpus: &Path, name: &str) -> Analysis {
    let f = facts::load(name);
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("tests/fixtures/recognition/sheets/{name}.json.gz"));
    let mut json = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(path).unwrap())
        .read_to_string(&mut json)
        .unwrap();
    let (part, mut a) = model::analyse(&corpus.join(&f.binding.file)).unwrap();
    let (r, features) = draftwright::bridge::read(&part, &a.binding.source_sha256, &json).unwrap();
    a.recognition = Some(r);
    a.features = features;
    a
}

fn recesses(a: &Analysis) -> Vec<&str> {
    a.features
        .iter()
        .filter(|f| f.kind == "section_recess")
        .map(|f| f.id.as_str())
        .collect()
}

/// The plan's items that state a section recess's measurement, as (parameter, view, label),
/// sorted.
fn stating(plan: &Plan, a: &Analysis) -> Vec<(String, String, String)> {
    let ids = recesses(a);
    let mut out: Vec<_> = plan
        .dimensions
        .iter()
        .filter(|d| {
            d.measurements
                .iter()
                .any(|m| ids.contains(&m.feature.as_str()))
        })
        .flat_map(|d| {
            let parameters = if d.id.starts_with("d:f:section_recess:") {
                vec![d.id.split_once('/').unwrap().1.to_string()]
            } else {
                // A coincident overall span can carry a recess location. Check the same
                // physical statement even when its drawing-owned carrier has another ID.
                d.measurements
                    .iter()
                    .filter(|m| ids.contains(&m.feature.as_str()))
                    .map(|m| m.parameter.clone())
                    .collect()
            };
            parameters
                .into_iter()
                .map(|parameter| {
                    (
                        parameter,
                        d.view.trim_start_matches("v:").to_string(),
                        d.label.clone(),
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect();
    out.sort();
    out
}

fn strs(v: &[(&str, &str, &str)]) -> Vec<(String, String, String)> {
    v.iter()
        .map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string()))
        .collect()
}

/// The recesses reported `dimensions_not_ported`.
fn not_ported(plan: &Plan, a: &Analysis) -> Vec<String> {
    let ids = recesses(a);
    let mut out: Vec<String> = plan
        .problems
        .iter()
        .filter(|p| p.code == "dimensions_not_ported")
        .flat_map(|p| p.subjects.iter())
        .filter(|s| ids.contains(&s.as_str()))
        .cloned()
        .collect();
    out.sort();
    out
}

/// Every recess item is drawn and says why it is there; and the recesses it states are not
/// also reported undimensioned.
fn drawn_and_claimed(plan: &Plan, a: &Analysis) {
    let reported = not_ported(plan, a);
    for d in plan
        .dimensions
        .iter()
        .filter(|d| d.id.starts_with("d:f:section_recess:"))
    {
        assert!(d.placed.is_some(), "{} is not drawn", d.id);
        assert!(d.default && !d.basis.is_empty(), "{d:?}");
        for m in &d.measurements {
            assert!(!reported.contains(&m.feature), "{}: {}", d.id, m.feature);
        }
    }
}

#[test]
fn m1000_pocket_hex_pocket_and_seat_are_stated_as_draftwright_states_them() {
    let Some(corpus) = corpus::dir() else {
        eprintln!("SKIPPED: the corpus is not found; set DRAFTWRIGHT_CORPUS");
        return;
    };
    let a = analysed(&corpus, "m1000");
    let plan = model::plan(&a, &Spec::default()).unwrap();
    // draftwright's sheet (tests/fixtures/sheets/m1000.json.gz) prints each of these, in the
    // same view, but for the pocket's y location, which it sends to the side view (ADR1-6: the
    // port keeps a pocket's position in the view that looks into it; known_dimensions.json).
    assert_eq!(
        stating(&plan, &a),
        strs(&[
            ("location_pocket.location.x", "plan", "39.335"),
            ("location_pocket.location.y", "plan", "10.187"),
            // Beyond draftwright: the hexagon's centre (#661).
            ("location_pocket.y", "side", "3.134"),
            ("location_pocket.z", "side", "9.258"),
            ("pocket_width.length", "plan", "2 × 2.81 × 3.446 DEEP"),
            (
                "polygon_across_flats.length",
                "side",
                "HEX 1.935 A/F × 2.104 DEEP"
            ),
            (
                "seat_diameter.diameter",
                "front",
                "ø2 × 12.593 LONG × 180° ARC"
            ),
            ("seat_location.location.x", "front", "48.414"),
            ("seat_location.location.y", "side", "6.297"),
            ("seat_location.location.z", "front", "23.139"),
        ])
    );
    let pocket = plan
        .dimensions
        .iter()
        .find(|d| d.label.ends_with("DEEP") && !d.label.starts_with("HEX"))
        .unwrap();
    let parameters: Vec<&str> = pocket
        .measurements
        .iter()
        .map(|m| m.parameter.as_str())
        .collect();
    assert_eq!(
        parameters,
        [
            "pocket_width.length",
            "pocket_length.length",
            "pocket_depth.length"
        ]
    );
    drawn_and_claimed(&plan, &a);
    // The triangular pocket and the four passages have no drafting grammar in draftwright (its
    // lint reports them unsupported): still reported here, one each.
    assert_eq!(not_ported(&plan, &a).len(), recesses(&a).len() - 3);
}

#[test]
fn m10046_pocket_is_called_out_and_located_in_the_view_that_looks_into_it() {
    let Some(corpus) = corpus::dir() else {
        eprintln!("SKIPPED: the corpus is not found; set DRAFTWRIGHT_CORPUS");
        return;
    };
    let a = analysed(&corpus, "m10046");
    let plan = model::plan(&a, &Spec::default()).unwrap();
    // draftwright prints the callout; it drops both locations (its lint: pocket_dim_dropped, "no
    // room beside the front", and pocket_not_located), whose values it gives as 22.963 and 7.691.
    assert_eq!(
        stating(&plan, &a),
        strs(&[
            ("location_pocket.x", "front", "22.963"),
            ("location_pocket.z", "front", "7.691"),
            (
                "pocket_width.length",
                "front",
                "5.042 × 11.698 × 10.559 DEEP"
            ),
        ])
    );
    // A sloping witness still passes through its arrow tip, including the
    // two-millimetre overshoot beyond the dimension line.
    for d in &plan.dimensions {
        if let Some(p) = &d.placed
            && p.arrows.len() == 2
            && p.lines.len() >= 3
        {
            for (witness, arrow) in p.lines[..2].iter().zip(&p.arrows) {
                let [a, b] = *witness;
                let t = arrow[0];
                let cross = (t[0] - a[0]) * (b[1] - a[1]) - (t[1] - a[1]) * (b[0] - a[0]);
                assert!(cross.abs() < 1e-6, "{}: arrow misses witness", d.id);
            }
        }
    }
    drawn_and_claimed(&plan, &a);
    assert_eq!(not_ported(&plan, &a).len(), recesses(&a).len() - 1);
}

#[test]
fn m10127_hex_pocket_states_its_size_across_flats_and_depth() {
    let Some(corpus) = corpus::dir() else {
        eprintln!("SKIPPED: the corpus is not found; set DRAFTWRIGHT_CORPUS");
        return;
    };
    let a = analysed(&corpus, "m10127");
    let plan = model::plan(&a, &Spec::default()).unwrap();
    assert_eq!(
        stating(&plan, &a),
        strs(&[
            // Beyond draftwright: the hexagon's centre (#661).
            ("location_pocket.x", "front", "13.890"),
            ("location_pocket.z", "front", "30.327"),
            (
                "polygon_across_flats.length",
                "front",
                "HEX 4.236 A/F × 9.96 DEEP"
            ),
        ])
    );
    let hex = &plan
        .dimensions
        .iter()
        .find(|d| d.label.starts_with("HEX"))
        .unwrap();
    // draftwright's values: 4.236456 across flats, 9.959 deep. Its quiddity call publishes the
    // record in the part's coordinates, the fixture in quiddity's own frame, each rounded to
    // 0.001 mm there, so the depth (the run interval's length) reads 9.960 here: the same label.
    let parameters: Vec<&str> = hex
        .measurements
        .iter()
        .map(|m| m.parameter.as_str())
        .collect();
    assert_eq!(
        parameters,
        ["polygon_across_flats.length", "pocket_depth.length"]
    );
    for (m, python) in hex.measurements.iter().zip([4.236456, 9.959]) {
        assert!((m.value - python).abs() <= 0.001 + 1e-9, "{m:?}");
    }
    drawn_and_claimed(&plan, &a);
    assert!(not_ported(&plan, &a).is_empty());
}

#[test]
fn ftc06_channels_state_their_widths_in_the_view_along_them() {
    // Preserve the exact captured metric labels and their placement recipe.
    let metric = Spec {
        units: draftwright::units::Units::Mm,
        ..Spec::default()
    };
    let Some(corpus) = corpus::dir() else {
        eprintln!("SKIPPED: the corpus is not found; set DRAFTWRIGHT_CORPUS");
        return;
    };
    let a = analysed(&corpus, "ftc06");
    let plan = model::plan(&a, &metric).unwrap();
    // A base and walls (quiddity's plates along two axes): each open channel's width, as
    // draftwright's seven dim_channel_* measurements, explicitly counted per projection.
    assert_eq!(
        stating(&plan, &a),
        strs(&[
            // Distinct modelled widths must no longer merge through one-decimal text.
            ("channel_width.length", "front", "3.102"),
            ("channel_width.length", "front", "3.103"),
            ("channel_width.length", "front", "3.132"),
            ("channel_width.length", "plan", "2× 12.7"),
            ("channel_width.length", "side", "2× 3.103"),
        ])
    );
    let claims: Vec<_> = plan
        .dimensions
        .iter()
        .flat_map(|d| &d.measurements)
        .filter(|m| m.parameter == "channel_width.length")
        .collect();
    assert_eq!(claims.len(), 7, "counting must retain every physical width");
    let owners: std::collections::BTreeSet<_> = claims.iter().map(|m| &m.feature).collect();
    assert_eq!(owners.len(), 7, "one independent width claim per channel");
    for d in plan.dimensions.iter().filter(|d| d.id.contains("channel")) {
        assert_eq!(d.kind, "linear", "{d:?}");
    }
    drawn_and_claimed(&plan, &a);
    // Its two 12- and 20-sided pockets have no drafting grammar (draftwright: "general pocket
    // requires a rounded rectangular profile").
    assert_eq!(not_ported(&plan, &a).len(), 2);
}

#[test]
fn ctc01_recesses_draftwright_does_not_dimension_stay_reported() {
    let Some(corpus) = corpus::dir() else {
        eprintln!("SKIPPED: the corpus is not found; set DRAFTWRIGHT_CORPUS");
        return;
    };
    let a = analysed(&corpus, "ctc01");
    let plan = model::plan(&a, &Spec::default()).unwrap();
    // Its plates lie along one axis, so its five channels are rebates the step ladder owns, as in
    // draftwright (which prints no channel width there); its two pockets are 12- and 20-sided.
    assert!(stating(&plan, &a).is_empty(), "{:?}", stating(&plan, &a));
    assert_eq!(not_ported(&plan, &a).len(), 7);
}

/// m1000 with a twin of its hexagonal pocket beside it, 5 mm away across its axis, and a twin of
/// its circular seat further along the same axis.
fn twinned(corpus: &Path) -> (Analysis, String, String) {
    let mut a = analysed(corpus, "m1000");
    let of = |a: &Analysis, kind: &str, shape: &str| {
        a.features
            .iter()
            .find(|f| {
                f.parameters.get("classification")
                    == Some(&serde_json::json!({ "feature_kind": kind, "section_shape": shape }))
            })
            .unwrap()
            .clone()
    };
    let mut hex = of(&a, "pocket", "hexagonal");
    let mut seat = of(&a, "channel", "circular");
    let (hex_id, seat_id) = (hex.id.clone(), seat.id.clone());
    hex.id = "f:section_recess:98".into();
    let g = &mut hex.parameters["geometry"]["frame"]["origin"][0];
    *g = serde_json::json!(g.as_f64().unwrap() + 5.0);
    seat.id = "f:section_recess:99".into();
    let run = &mut seat.parameters["geometry"]["run_interval"];
    let [lo, hi] = [run[0].as_f64().unwrap(), run[1].as_f64().unwrap()];
    *run = serde_json::json!([lo + 20.0, hi + 20.0]);
    a.features.extend([hex, seat]);
    (a, hex_id, seat_id)
}

#[test]
fn identical_hex_pockets_and_coaxial_seats_are_counted_once() {
    let Some(corpus) = corpus::dir() else {
        eprintln!("SKIPPED: the corpus is not found; set DRAFTWRIGHT_CORPUS");
        return;
    };
    let (a, hex, seat) = twinned(&corpus);
    let plan = model::plan(&a, &Spec::default()).unwrap();
    let by = |id: &str| {
        plan.dimensions
            .iter()
            .find(|d| d.id.starts_with(&format!("d:{id}/")) && d.kind == "callout")
            .unwrap()
    };
    // draftwright batches hexagonal pockets by axis, opening and label, and coaxial seats by
    // axis, centre and label (`polygonal_prism_jobs`, `circular_recess_jobs`).
    let h = by(&hex);
    assert_eq!(h.label, "2× HEX 1.935 A/F × 2.104\nDEEP");
    let features: Vec<&str> = h.measurements.iter().map(|m| m.feature.as_str()).collect();
    assert_eq!(
        features,
        [
            hex.as_str(),
            hex.as_str(),
            "f:section_recess:98",
            "f:section_recess:98"
        ]
    );
    let s = by(&seat);
    assert_eq!(s.label, "2× ø2 × 12.593 LONG × 180°\nARC");
    assert_eq!(s.measurements.len(), 6);
    // Across the axis the two seats share their locations; along it each has its own.
    let located: Vec<(String, usize)> = plan
        .dimensions
        .iter()
        .filter(|d| {
            d.measurements
                .iter()
                .any(|m| m.parameter.starts_with("seat_location."))
        })
        .map(|d| {
            (
                d.label.clone(),
                d.measurements
                    .iter()
                    .filter(|m| m.parameter.starts_with("seat_location."))
                    .count(),
            )
        })
        .collect();
    assert_eq!(
        located,
        [
            ("48.414".to_string(), 2),
            ("23.139".to_string(), 2),
            ("6.297".to_string(), 1),
            ("26.297".to_string(), 1),
        ]
    );
}

#[test]
fn recess_items_can_be_omitted_by_id_and_planning_is_deterministic() {
    let Some(corpus) = corpus::dir() else {
        eprintln!("SKIPPED: the corpus is not found; set DRAFTWRIGHT_CORPUS");
        return;
    };
    let a = analysed(&corpus, "m1000");
    let plan = model::plan(&a, &Spec::default()).unwrap();
    let ids: Vec<String> = plan
        .dimensions
        .iter()
        .filter(|d| d.id.starts_with("d:f:section_recess:"))
        .map(|d| d.id.clone())
        .chain(
            plan.omitted
                .iter()
                .filter(|o| {
                    o.id.starts_with("d:f:section_recess:")
                        && matches!(o.state, draftwright::items::State::Covered { .. })
                })
                .map(|o| o.id.clone()),
        )
        .collect();
    assert_eq!(
        ids.len(),
        10,
        "all ten recess items remain addressable, including the location conveyed by the overall span: {ids:?}"
    );
    for id in &ids {
        let mut spec = Spec::default();
        spec.dimensions.insert(
            id.clone(),
            serde_json::from_str(r#"{"omit": true}"#).unwrap(),
        );
        let again = model::plan(&a, &spec).unwrap();
        assert!(again.dimensions.iter().all(|d| d.id != *id));
        assert!(again.omitted.iter().any(|o| o.id == *id));
        // Omitting one moves no other (ARCH0003-2).
        for d in &again.dimensions {
            let before = plan.dimensions.iter().find(|b| b.id == d.id).unwrap();
            assert_eq!(
                d.placed, before.placed,
                "{} moved when {id} was omitted",
                d.id
            );
        }
    }
    assert_eq!(
        serde_json::to_string(&plan).unwrap(),
        serde_json::to_string(&model::plan(&a, &Spec::default()).unwrap()).unwrap()
    );
}

/// A counted form must retain separately located seats, including when its
/// carrier is omitted and a remaining seat has to carry its own full form.
#[test]
fn identical_located_seats_keep_all_claims_and_promote_a_survivor() {
    let Some(corpus) = corpus::dir() else { return };
    let (mut a, _, original) = twinned(&corpus);
    let twin = a
        .features
        .iter_mut()
        .find(|f| f.id == "f:section_recess:99")
        .unwrap();
    let run = twin.parameters["geometry"]["frame"]["run"]
        .as_array()
        .unwrap();
    let across = run
        .iter()
        .position(|c| c.as_f64().unwrap().abs() < 0.5)
        .unwrap();
    let x = &mut twin.parameters["geometry"]["frame"]["origin"][across];
    *x = serde_json::json!(x.as_f64().unwrap() + 5.0);
    let full = model::plan(&a, &Spec::default()).unwrap();
    let carrier = full
        .dimensions
        .iter()
        .find(|d| {
            d.measurements
                .iter()
                .any(|m| m.feature == original && m.parameter == "seat_diameter.diameter")
        })
        .unwrap();
    assert_eq!(carrier.label, "2× ø2 × 12.593 LONG × 180°\nARC");
    for feature in [&original[..], "f:section_recess:99"] {
        for parameter in [
            "seat_diameter.diameter",
            "seat_run.length",
            "seat_sweep.angle",
        ] {
            assert_eq!(
                carrier
                    .measurements
                    .iter()
                    .filter(|m| m.feature == feature && m.parameter == parameter)
                    .count(),
                1
            );
        }
        assert!(full.dimensions.iter().any(|d| {
            d.measurements
                .iter()
                .any(|m| m.feature == feature && m.parameter.starts_with("seat_location."))
        }));
    }
    assert!(full.omitted.iter().any(|o| o.id == "d:f:section_recess:99/seat_diameter.diameter"
        && matches!(&o.state, draftwright::items::State::Covered { by } if by == &carrier.id)));
    let mut spec = Spec::default();
    spec.dimensions.entry(carrier.id.clone()).or_default().omit = true;
    let edited = model::plan(&a, &spec).unwrap();
    let promoted = edited
        .dimensions
        .iter()
        .find(|d| {
            d.measurements.iter().any(|m| {
                m.feature == "f:section_recess:99" && m.parameter == "seat_diameter.diameter"
            })
        })
        .unwrap();
    assert_eq!(promoted.label, "ø2 × 12.593 LONG × 180° ARC");
    assert!(promoted.placed.is_some());
}

#[test]
fn coincident_pattern_and_pocket_centres_share_location_ink_and_claims() {
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(
        include_bytes!("fixtures/parts/electronics-enclosure-base.step.gz").as_slice(),
    )
    .read_to_end(&mut bytes)
    .unwrap();
    let (_, a) = model::analyse_native_step(Path::new("enclosure.step"), &bytes).unwrap();
    let p = model::plan_recovered(&a, &Spec::default()).unwrap();
    assert_eq!(p.sheet.size, "A4");
    for (axis, value) in [("x", 50.), ("y", 35.)] {
        let pattern = format!("location.length.{axis}");
        let pocket = format!("location_pocket.location.{axis}");
        let stated: Vec<_> = p
            .dimensions
            .iter()
            .filter(|d| {
                d.measurements
                    .iter()
                    .any(|m| m.parameter == pattern || m.parameter == pocket)
            })
            .collect();
        assert_eq!(
            stated.len(),
            1,
            "{axis}: {:?}",
            stated.iter().map(|d| &d.id).collect::<Vec<_>>()
        );
        assert!(stated[0].placed.is_some());
        assert!(
            stated[0]
                .measurements
                .iter()
                .any(|m| m.parameter == pattern && (m.value - value).abs() < 1e-6)
        );
        assert!(
            stated[0]
                .measurements
                .iter()
                .any(|m| m.parameter == pocket && (m.value - value).abs() < 1e-6)
        );
    }
    assert!(p.dimensions.iter().any(|d| {
        d.measurements
            .iter()
            .any(|m| m.parameter == "grid_pitch.length.row" && (m.value - 50.).abs() < 1e-6)
    }));
}

/// A plan's drawn heights and covered rungs, and the drawing check's hexagon, leader and location
/// findings, for one of our own hexagon parts (`tests/fixtures/parts/hexagons.md`).
fn hexagon_part(file: &str, spec: serde_json::Value) -> (Plan, Vec<String>, Vec<String>) {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/parts")
        .join(file);
    let spec: Spec = serde_json::from_value(spec).unwrap();
    let (part, a) = model::analyse_native(&file).unwrap();
    let plan = model::plan_escalated(&a, &spec).unwrap();
    let font = draftwright::text::Font::open(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fonts")
            .join(draftwright::dims::FONT),
    )
    .unwrap();
    let drawing = model::render(&part, &a, &plan, &font).unwrap();
    let codes = draftwright::lint::lint(&a, &drawing)
        .into_iter()
        .map(|i| i.code)
        .filter(|c| c.contains("hex_") || c.contains("recess_leader") || c.contains("located"))
        .collect();
    let rungs = plan
        .dimensions
        .iter()
        .filter(|d| d.id.starts_with("d:step_level/step_height"))
        .map(|d| d.label.clone())
        .collect();
    (plan, rungs, codes)
}

/// Heights are measured from the top here. The hexagon's own sides, 9 and 15 below it, are not
/// drawn; the block's underside, 17 below it, is, though a side lies 17 above the bottom (#661).
#[test]
fn a_real_step_survives_beside_a_hexagon_measured_from_the_top() {
    let (plan, rungs, codes) = hexagon_part("hexagon-round-bottom.step.gz", serde_json::json!({}));
    assert_eq!(rungs, ["17"]);
    assert!(plan.dimensions.iter().any(|d| d.label == "HEX 6 A/F THRU"));
    assert!(codes.is_empty(), "{codes:?}");
}

/// Two blind half rounds share one radius callout. The hole's location states where the first
/// lies; nothing states it for the second, so the drawing says so (#667). Without the hole's
/// location neither has a position.
#[test]
fn a_blind_half_round_without_a_position_is_reported() {
    let located = |omit: bool| {
        let (plan, ..) = hexagon_part(
            "blind-half-rounds.step.gz",
            serde_json::json!({
                "dimensions": {"d:f:hole:f8/location.length.x": {"omit": omit}}
            }),
        );
        assert!(plan.dimensions.iter().any(|d| d.label == "2× R5"));
        plan.problems
            .into_iter()
            .filter(|p| p.code == "feature_not_located" && p.id.ends_with(":half_round"))
            .map(|p| {
                assert_eq!(p.severity, "warning");
                assert!(p.message.ends_with("along x."), "{}", p.message);
                p.subjects.concat()
            })
            .collect::<Vec<_>>()
    };
    let [first, second] = ["f:cylindrical_profile:f7", "f:cylindrical_profile:f5"];
    assert_eq!(located(false), [second]);
    assert_eq!(located(true), [second, first]);
}

/// The finished drawing of one of the half-round boss parts: only it checks where leaders end.
fn half_round_bosses(file: &str, spec: serde_json::Value) -> Plan {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/parts")
        .join(file);
    let (_, a) = model::analyse_native(&file).unwrap();
    let spec: Spec = serde_json::from_value(spec).unwrap();
    model::plan_recovered(&a, &spec).unwrap()
}

/// The front view shows the arc of a half-round boss behind the part only as a hidden edge, so its
/// radius is left out and reported. A Spec that names the dimension keeps it, dashed edge and all.
#[test]
fn a_half_rounds_radius_that_only_a_hidden_edge_shows_is_left_out_and_reported() {
    let id = "d:f:cylindrical_profile:f6/cylindrical_profile.radius";
    let plan = |spec| half_round_bosses("half-round-boss-behind.step.gz", spec);
    let codes = |p: &Plan, code: &str| p.problems.iter().filter(|q| q.code == code).count();

    let default = plan(serde_json::json!({}));
    assert!(default.dimensions.iter().all(|d| d.id != id));
    let omitted = default.omitted.iter().find(|o| o.id == id).unwrap();
    assert_eq!(omitted.label, "R9");
    assert_eq!(
        omitted.state,
        draftwright::items::State::not_drawable("feature_not_dimensioned")
    );
    let reported: Vec<_> = (default.problems.iter())
        .filter(|p| p.code == "feature_not_dimensioned")
        .collect();
    assert_eq!(reported.len(), 1);
    assert_eq!(reported[0].severity, "warning");
    assert_eq!(reported[0].subjects, [id, "f:cylindrical_profile:f6"]);
    let message = &reported[0].message;
    assert!(
        message.contains("R9 is not drawn: the front view shows its arc only"),
        "{message}"
    );
    assert_eq!(codes(&default, "leader_to_hidden_edge"), 0);

    // It says which entry draws it all the same; a tolerance or precision names it too. That
    // leaves the leader's own finding, so it is no fix to offer.
    let view = serde_json::json!({"view": "front"});
    assert!(
        message.ends_with("place it in the front view in the Spec."),
        "{message}"
    );
    assert!(reported[0].fix.is_empty());
    for spec in [
        serde_json::json!({"dimensions": {id: {"place": view}}}),
        serde_json::json!({"dimensions": {id: {"tolerance": "±0.2"}}}),
        serde_json::json!({"precision": {id: 1}}),
    ] {
        let named = plan(spec.clone());
        let drawn = named.dimensions.iter().find(|d| d.id == id);
        assert!(drawn.is_some_and(|d| d.placed.is_some()), "{spec}");
        assert_eq!(codes(&named, "feature_not_dimensioned"), 0, "{spec}");
        assert_eq!(codes(&named, "leader_to_hidden_edge"), 1, "{spec}");
    }
}

/// One callout counts a hidden boss and an equal one the plan view shows. It is not left out.
#[test]
fn a_radius_a_view_shows_on_one_half_round_is_not_left_out() {
    let plan = half_round_bosses("half-round-bosses.step.gz", serde_json::json!({}));
    let drawn = plan.dimensions.iter().find(|d| d.label == "2× R9");
    assert!(drawn.is_some_and(|d| d.placed.is_some()));
    assert!(
        plan.problems
            .iter()
            .all(|p| p.code != "feature_not_dimensioned")
    );
}

/// The general note states the pads' R5. With the hidden boss's R7 left out it would give the boss
/// R5 too, so the pads are called out instead; it returns when the Spec shows the boss's radius.
#[test]
fn a_general_radius_note_gives_way_where_it_would_be_wrong() {
    let plan = |spec| half_round_bosses("half-round-boss-note.step.gz", spec);
    let drawn = |p: &Plan| {
        let radii = p.dimensions.iter().filter(|d| d.placed.is_some());
        let radii = radii.map(|d| d.label.clone());
        let notes = p.notes.iter().filter(|n| n.placed.is_some());
        radii
            .filter(|l| l.contains('R'))
            .chain(notes.map(|n| n.text.clone()))
            .collect::<Vec<_>>()
    };
    let default = plan(serde_json::json!({}));
    assert_eq!(drawn(&default), ["6× R5"]);
    let id = &default.omitted.iter().find(|o| o.label == "R7").unwrap().id;
    for (entry, want) in [
        (serde_json::json!({"omit": true}), vec!["6× R5"]),
        (
            serde_json::json!({"place": {"view": "front"}}),
            vec!["R7", "ALL UNSPECIFIED RADII R5"],
        ),
    ] {
        let p = plan(serde_json::json!({"dimensions": {id: entry}}));
        assert_eq!(drawn(&p), want);
        assert!(p.problems.iter().all(|q| q.code != "notes_not_placed"));
    }
}

/// mfcadpp_holdout/467's slot length starts at its half round's centre, to within the hundredth
/// recognition rounds to, so the half round has its position (#667).
#[test]
fn a_dimension_that_starts_at_a_half_rounds_centre_locates_it() {
    let Some(root) = std::env::var_os("DRAFTWRIGHT_CORPUS") else {
        eprintln!("SKIPPED: the corpus is not found; set DRAFTWRIGHT_CORPUS");
        return;
    };
    let file = Path::new(&root).join("mfcadpp_holdout/467.step");
    // By default the radius is left out, as only a hidden edge shows its arc; naming its view
    // draws it. Either way the half round has its position.
    let id = "d:f:cylindrical_profile:f6/cylindrical_profile.radius";
    for (spec, radius) in [
        (serde_json::json!({}), false),
        (
            serde_json::json!({"dimensions": {id: {"place": {"view": "side"}}}}),
            true,
        ),
    ] {
        let (plan, ..) = hexagon_part(file.to_str().unwrap(), spec);
        let drawn = |label: &str| plan.dimensions.iter().any(|d| d.label == label);
        assert_eq!(drawn("R2.336"), radius);
        assert!(drawn("11.59"));
        let mut problems = plan.problems.iter();
        assert!(!problems.any(|p| p.code == "feature_not_located"));
    }
}

/// Four level hexagons share one height to their centres, whichever side it is measured from,
/// and the check credits it to each of them.
#[test]
fn level_hexagons_share_the_height_of_their_centres() {
    for (spec, height) in [
        (serde_json::json!({}), "7"),
        (serde_json::json!({"origin": {"z": "max"}}), "10"),
    ] {
        let (plan, rungs, codes) = hexagon_part("hexagon-row.step.gz", spec);
        assert!(rungs.is_empty(), "{rungs:?}");
        let heights: Vec<_> = plan
            .dimensions
            .iter()
            .filter(|d| d.id.ends_with("/location_pocket.z"))
            .map(|d| (d.label.as_str(), d.measurements.len()))
            .collect();
        assert_eq!(heights, [(height, 4)]);
        assert!(codes.is_empty(), "{codes:?}");
    }
}

/// Hexagons round a pattern's holes are placed by the pattern: a bolt circle by its centre and
/// diameter only when a hole lies on its horizontal or vertical centre line, a grid by its
/// location and both pitches, wherever the drawing states them. Without one of the pitches or an
/// on-axis bolt-circle hole their centres are not stated, and the heights to their sides return.
#[test]
fn hexagons_round_a_hole_pattern_are_placed_by_all_of_it() {
    let none = serde_json::json!({});
    let (plan, rungs, _) = hexagon_part("hexagon-bolt-circle.step.gz", none.clone());
    assert!(plan.dimensions.iter().any(|d| d.label.contains("BC")));
    assert_eq!(rungs.len(), 12, "{rungs:?}");
    let (plan, rungs, _) = hexagon_part("hexagon-bolt-circle-level.step.gz", none.clone());
    assert!(plan.dimensions.iter().any(|d| d.label.contains("BC")));
    assert!(rungs.is_empty(), "{rungs:?}");
    let grid = "hexagon-grid.step.gz";
    let (plan, rungs, _) = hexagon_part(grid, none);
    assert!(rungs.is_empty(), "{rungs:?}");
    let pitches: Vec<_> = plan
        .dimensions
        .iter()
        .filter(|d| d.id.contains("/grid_pitch.length."))
        .map(|d| d.id.clone())
        .collect();
    assert_eq!(pitches.len(), 2, "{pitches:?}");
    for id in pitches {
        let spec = serde_json::json!({"dimensions": {id.clone(): {"omit": true}}});
        assert_eq!(hexagon_part(grid, spec).1.len(), 4, "{id}");
    }
    let (plan, rungs, _) = hexagon_part(grid, serde_json::json!({"hole_table": "always"}));
    assert!(!plan.hole_tables.is_empty());
    assert!(rungs.is_empty(), "{rungs:?}");
}

/// Omitting the view that draws a hexagon's callout and centre leaves them undrawable, so the
/// heights to its sides must not be covered by them (#661).
#[test]
fn heights_to_a_hexagons_sides_stay_when_its_view_is_omitted() {
    let (plan, rungs, _) = hexagon_part(
        "hexagon-thru.step.gz",
        serde_json::json!({"views": {"front": {"omit": true}}}),
    );
    assert_eq!(rungs, ["4", "10"]);
    assert!(
        plan.omitted
            .iter()
            .all(|o| !o.id.starts_with("d:step_level/step_height"))
    );
    for suffix in [
        "polygon_across_flats.length",
        "location_pocket.x",
        "location_pocket.z",
    ] {
        let d = plan
            .dimensions
            .iter()
            .find(|d| d.id.ends_with(suffix))
            .unwrap();
        assert!(
            matches!(d.state, draftwright::items::State::NotDrawable { .. }),
            "{d:?}"
        );
    }
}

/// A reference value is for information only: with the hexagon's callout or centre made one, the
/// heights to its sides are drawn. A basic value still takes their place.
#[test]
fn a_reference_callout_or_centre_leaves_the_heights_to_a_hexagons_sides() {
    for (part, style, heights) in [
        ("polygon_across_flats.length", "reference", &["4", "10"][..]),
        ("location_pocket.x", "reference", &["4", "10"]),
        ("location_pocket.z", "reference", &["4", "10"]),
        ("location_pocket.x", "basic", &[]),
    ] {
        let id = format!("d:f:section_recess:f6/{part}");
        let (plan, rungs, _) = hexagon_part(
            "hexagon-thru.step.gz",
            serde_json::json!({"dimensions": {id.clone(): {"style": style}}}),
        );
        assert_eq!(rungs, heights, "{part} {style}");
        let d = plan.dimensions.iter().find(|d| d.id == id).unwrap();
        assert!(d.placed.is_some(), "{part}");
        assert_eq!(
            d.label.starts_with('('),
            style == "reference",
            "{}",
            d.label
        );
    }
}

/// The heights a reference hexagon callout brings back get lanes of their own, at no smaller scale
/// than the part has without the callout. A reference that brings none back moves nothing.
#[test]
fn heights_back_beside_a_reference_hexagon_callout_overlap_nothing() {
    let recovered = |file: &str, spec: serde_json::Value| {
        let file = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/parts")
            .join(file);
        let (_, a) = model::analyse_native(&file).unwrap();
        model::plan_recovered(&a, &serde_json::from_value(spec).unwrap()).unwrap()
    };
    let heights = |p: &Plan| {
        (p.dimensions.iter())
            .filter(|d| d.id.starts_with("d:step_level/step_height") && d.placed.is_some())
            .count()
    };
    let pair = |p: &Plan| (p.sheet.size.clone(), p.sheet.scale.clone());
    for file in [
        "hexagon-thru.step.gz",
        "hexagon-row.step.gz",
        "hexagon-round-bottom.step.gz",
    ] {
        let plain = recovered(file, serde_json::json!({}));
        let id = |part: &str| {
            let d = plain.dimensions.iter().find(|d| d.id.ends_with(part));
            d.unwrap_or_else(|| panic!("{file}: no {part}")).id.clone()
        };
        let edited = |id: &str, edit: serde_json::Value| {
            recovered(file, serde_json::json!({"dimensions": {id: edit}}))
        };
        for part in [
            "polygon_across_flats.length",
            "location_pocket.x",
            "location_pocket.z",
        ] {
            let plan = edited(&id(part), serde_json::json!({"style": "reference"}));
            assert!(heights(&plan) > heights(&plain), "{file} {part}");
            let clashes: Vec<_> = plan
                .problems
                .iter()
                .filter(|p| {
                    p.code == "dimension_line_shared"
                        || p.code == "annotation_overlap"
                        || p.code == "annotation_ink_overlap"
                })
                .map(|p| &p.message)
                .collect();
            assert!(clashes.is_empty(), "{file} {part}: {clashes:?}");
            let omitted = edited(&id(part), serde_json::json!({"omit": true}));
            assert_eq!(plan.sheet.size, omitted.sheet.size, "{file} {part}");
            assert!(
                plan.sheet.scale_factor >= omitted.sheet.scale_factor,
                "{file} {part}: {} against {}",
                plan.sheet.scale,
                omitted.sheet.scale
            );
        }
        let width = edited(
            &id("/width.length"),
            serde_json::json!({"style": "reference"}),
        );
        assert_eq!(heights(&width), heights(&plain), "{file}");
        assert_eq!(pair(&width), pair(&plain), "{file}");
    }
}

/// Authored parity turns a `not_authored` height into `covered` only when every dependency of the
/// default omission is kept in the author's set, not just the one named owner (#661).
#[test]
fn authored_parity_requires_all_dependencies_of_a_covered_hex_height() {
    let hex = "d:f:section_recess:f6/polygon_across_flats.length";
    let (plan, ..) = hexagon_part(
        "hexagon-thru.step.gz",
        serde_json::json!({
            "dimension_source": "authored",
            "dimensions": { hex: {} }
        }),
    );
    let heights: Vec<_> = plan
        .omitted
        .iter()
        .filter(|o| o.id.starts_with("d:step_level/step_height"))
        .collect();
    assert_eq!(heights.len(), 2, "{heights:?}");
    for h in heights {
        assert_eq!(h.state, draftwright::items::State::NotAuthored, "{h:?}");
    }
    let (plan, ..) = hexagon_part(
        "hexagon-thru.step.gz",
        serde_json::json!({
            "dimension_source": "authored",
            "dimensions": {
                hex: {},
                "d:f:section_recess:f6/location_pocket.x": {},
                "d:f:section_recess:f6/location_pocket.z": {}
            }
        }),
    );
    let heights: Vec<_> = plan
        .omitted
        .iter()
        .filter(|o| o.id.starts_with("d:step_level/step_height"))
        .collect();
    assert_eq!(heights.len(), 2, "{heights:?}");
    for h in heights {
        assert!(
            matches!(&h.state, draftwright::items::State::Covered { by } if by == hex),
            "{h:?}"
        );
    }
}

/// Authoring exactly the drawn dimensions of a row of hexagons that share one height must
/// give the same omitted items and states as the automatic plan: a dependency covered by a
/// kept item counts (#661).
#[test]
fn authored_parity_counts_dependencies_covered_by_kept_items() {
    let (auto, rungs, _) = hexagon_part("hexagon-row.step.gz", serde_json::json!({}));
    assert!(rungs.is_empty(), "{rungs:?}");
    assert!(auto.omitted.iter().any(|o| {
        o.id.ends_with("/location_pocket.z")
            && matches!(o.state, draftwright::items::State::Covered { .. })
    }));
    assert!(auto.omitted.iter().any(|o| {
        o.id.starts_with("d:step_level/step_height")
            && matches!(o.state, draftwright::items::State::Covered { .. })
    }));
    let dims: serde_json::Map<String, serde_json::Value> = auto
        .dimensions
        .iter()
        .map(|d| (d.id.clone(), serde_json::json!({})))
        .collect();
    let (authored, rungs, _) = hexagon_part(
        "hexagon-row.step.gz",
        serde_json::json!({
            "dimension_source": "authored",
            "dimensions": dims
        }),
    );
    assert!(rungs.is_empty(), "{rungs:?}");
    fn omitted(p: &Plan) -> std::collections::BTreeMap<&str, &draftwright::items::State> {
        p.omitted
            .iter()
            .map(|o| (o.id.as_str(), &o.state))
            .collect()
    }
    assert_eq!(omitted(&authored), omitted(&auto));
}
