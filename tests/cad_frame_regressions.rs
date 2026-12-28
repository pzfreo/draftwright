//! Exact reviewed CAD-frame layout regressions; information and sheet bounds remain guarded.
#[path = "common/support.rs"]
#[macro_use]
mod support;
use crate::cache;
use std::path::Path;
part_cases!(accepted_cad_frame_layout;
    stc09 => "nist_stc_09_asme1_ap242-e4.stp",
    stc09_mm => "nist_stc_09_asme1_ap242-e4.stp:mm",
    ftc07 => "nist_ftc_07_asme1_ap242-e2.stp",
    ftc07_mm => "nist_ftc_07_asme1_ap242-e2.stp:mm",
    ftc10 => "nist_ftc_10_asme1_ap242-e2.stp",
    stc06 => "nist_stc_06_asme1_ap242-e3.stp",
    stc10 => "nist_stc_10_asme1_ap242-e2.stp",
    assembly => "assembly_plate_pin.step",
    hw_assembly => "hw_assembly_plate_pin_intent.step",
    angle => "specify-main-angle-bracket.step"
);
fn accepted_cad_frame_layout(file: &str) {
    let (size, scale, counts, crossings) = match file {
        // Retain main's exact metric regression alongside the declared-inch default.
        "nist_stc_09_asme1_ap242-e4.stp:mm" => ("A1", "1:2", [212, 66, 0, 0, 8, 0], [15, 67, 115]),
        // 2026-11-15: declared inches select ANSI. The exhausted seed at C 1:12
        // was below the readable floor; recovery now keeps the measured fitting
        // E 1:1 candidate, preserving every carried requirement. These exact
        // lower counts retain its remaining source-PMI conflicts for review.
        // 2026-11-16: the checked interior slot-size retry removes one
        // dimension-line and one witness crossing, keeping all views/requirements.
        // 2026-11-16, Paul accepted (with E 1:1): the f59 seat-diameter
        // callout's leader is 94.7 paper mm (75 mm limit); f94's slot-width
        // callout runs 42.5 mm across front, crossing 5 lines versus 1 on exit.
        // Sixteen bounded offset trials shortened/flipped these routes, but
        // increased extension-line crossings and displaced source-PMI frames.
        // Keep the exact remaining counts until a no-regression route exists.
        // 2026-12-24, the new quiddity reads the exact half round f91 as a cylindrical profile:
        // the profile frame on f91 hangs on its new R.070 callout, clearing four leader crossings
        // and one label_crowded (80 → 76 crossings).
        "nist_stc_09_asme1_ap242-e4.stp" => ("ANSI E", "1:1", [76, 30, 0, 1, 4, 1], [5, 26, 46]),
        // 2026-11-14: below-band preference restores the approved A2 1:2.
        // 2026-11-14: repair clears 3 crossings and 4 feature contacts.
        // 2026-11-15, Paul accepted: on A2 1:2 the 4x 7.137 counterbore callout's leader crosses
        // one more of its own front view's inner wall lines than the shortest route
        // (leader_across_view 0 -> 1). Three bounded attempts (placement, view re-spacing,
        // ownership) found no clean route, and the drawing reads cleanly (#478).
        "nist_ftc_07_asme1_ap242-e2.stp:mm" => ("A2", "1:2", [10, 2, 3, 1, 8, 0], [0, 4, 2]),
        // 2026-11-15: declared inches select ANSI C at 1:2. Normal datum
        // bends and a final pattern-column retry clear the witness band without
        // tilting scoped rings. The final retry also clears three crossings and
        // eight extension-through-feature findings from the first inch repair.
        // All remaining dimension-stroke contacts stay exact and within main's limits.
        "nist_ftc_07_asme1_ap242-e2.stp" => ("ANSI C", "1:2", [4, 0, 3, 0, 0, 0], [0, 4, 0]),
        // 2026-11-14: repair preserving shared rows clears 11 crossings and 13 feature contacts.
        // 2026-11-27, Paul accepted with the quiddity 0.6.0 move ("Merge, then fix routing"): the
        // merged 72× R1 fillet run moved the ⌖⌀0.8 H K L frame beside the ⟂ H frame (+2
        // crossings) and its callout meets one more hidden edge. Routing fix to follow.
        "nist_ftc_10_asme1_ap242-e2.stp" => ("A1", "1:1", [57, 12, 8, 0, 3, 0], [15, 16, 31]),
        // 2026-11-14: bounded frame repair clears 7 crossings at the unchanged A0 1:1.
        "nist_stc_06_asme1_ap242-e3.stp" => ("A0", "1:1", [17, 0, 0, 0, 4, 1], [0, 6, 9]),
        // The attached cylindricity/position rows intentionally share an edge;
        // that pair no longer contributes a false label_crowded notice.
        // 2026-11-14: repair preserving shared rows clears 21 crossings and 19 feature contacts.
        // 2026-11-27, Paul accepted with the quiddity 0.6.0 move ("Merge, then fix routing"):
        // datum J is drawn again (#452), and its symmetry and position frames cross the ⌀5.5
        // hole leaders and each other (crossings 33 → 55, leader_through_feature 0 → 9).
        // Routing fix to follow.
        "nist_stc_10_asme1_ap242-e2.stp" => ("A1", "1:1", [55, 9, 5, 1, 2, 0], [8, 13, 33]),
        // Both inclined projections and the plate's basic dimensions fit at
        // the ordinary scale. A3 keeps the handwritten drawing's crowding at
        // main's three contacts and clears its bore leader crossing.
        "assembly_plate_pin.step" => ("A3", "1:1", [1, 1, 0, 0, 2, 0], [0, 0, 1]),
        "hw_assembly_plate_pin_intent.step" => ("A3", "1:2", [3, 1, 0, 0, 3, 0], [2, 0, 1]),
        // The shorter stock witness leaves one of main's two leader crossings.
        "specify-main-angle-bracket.step" => ("A4", "1:1", [1, 0, 0, 0, 1, 0], [0, 1, 0]),
        _ => unreachable!(),
    };
    let metric = file.ends_with(":mm");
    let file = file.strip_suffix(":mm").unwrap_or(file);
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pmi");
    let path = if file == "specify-main-angle-bracket.step" {
        fixture.join(format!("{file}.gz"))
    } else {
        fixture.join("step").join(format!("{file}.gz"))
    };
    let (_, a) = cache::native(&path);
    let p = if metric {
        draftwright::model::plan_recovered(
            &a,
            &draftwright::model::Spec {
                units: draftwright::units::Units::Mm,
                ..Default::default()
            },
        )
        .unwrap()
    } else {
        cache::default_plan(&a, true)
    };
    // Exact layout pins; cases still awaiting maintainer acceptance are marked above.
    assert_eq!(
        (p.sheet.size.as_str(), p.sheet.scale.as_str()),
        (size, scale)
    );
    let codes = [
        "annotation_leader_crossing",
        "leader_through_feature",
        "leader_to_hidden_edge",
        "leader_across_view",
        "label_crowded",
        "annotation_leader_long",
    ];
    assert_eq!(
        codes.map(|code| p.problems.iter().filter(|q| q.code == code).count()),
        counts
    );
    assert_eq!(
        ["arrow", "dimension_line", "extension_line"].map(|kind| {
            p.problems
                .iter()
                .filter(|q| {
                    q.code == "annotation_leader_crossing"
                        && q.crossing_kinds.iter().any(|k| k == kind)
                })
                .count()
        }),
        crossings
    );
    assert!(!p.problems.iter().any(|q| matches!(
        q.code.as_str(),
        "annotation_off_sheet" | "pinned_view_off_sheet"
    )));
    if file == "specify-main-angle-bracket.step" {
        let auxiliaries: Vec<_> = p
            .views
            .iter()
            .filter_map(|v| v.auxiliary.as_ref())
            .collect();
        assert_eq!(auxiliaries.len(), 1);
        assert_eq!(auxiliaries[0].anchor, "f:hole:f9");
        assert_eq!(auxiliaries[0].parent, "v:front");
        assert!(!auxiliaries[0].edge_on);
    }
    if file.contains("tc_10_") {
        // Two bosses behind the part: only a hidden edge shows their arcs, so their radius is
        // left out and reported once, and no other radius is lost with it.
        assert!(p.dimensions.iter().all(|d| !d.label.contains("R7.5")));
        let reported = |text: &str| {
            let problems = p.problems.iter();
            problems.filter(|q| q.message.contains(text)).count()
        };
        assert_eq!(reported("2× R7.5 is not drawn"), 1);
        assert_eq!(reported("cannot assert a blanket radius"), 0);
        // STC-10's general note would give the bosses its radius: its own blends are called out.
        if file.starts_with("nist_stc") {
            let mut blends = p.dimensions.iter().filter(|d| d.label == "4× R0.2");
            assert!(blends.any(|d| d.placed.is_some()));
            assert!(p.notes.iter().all(|n| !n.text.contains("UNSPECIFIED")));
        }
    }
    if file == "assembly_plate_pin.step" {
        for (faces, label) in [
            ("f1,11", "30"),
            ("f0,11", "95"),
            ("f1,6", "15"),
            ("f0,6", "20"),
            ("f1,10", "45"),
            ("f0,10", "50"),
            ("f0,12", "80"),
        ] {
            let id = format!("d:pmi:dimension.linear.basic:p0:{faces}/linear.basic");
            let dimension = p.dimensions.iter().find(|d| d.id == id).expect(&id);
            assert_eq!(dimension.label, label);
            assert_eq!(dimension.view, "v:plan");
            assert!(dimension.placed.is_some());
        }
    }
}
