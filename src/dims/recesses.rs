//! Section recesses (quiddity's `SectionRecess`, the Analysis's `section_recess` features) that
//! draftwright reads as pockets, hexagonal pockets, circular seats or open channels
//! (`section_recess_fields`), dimensioned as its sheets state them (`annotations/_pocket_pad.py`,
//! `_polygonal_prisms.py`, `_circular_recesses.py`, `_thin_profiles.py`, and the pocket and seat
//! locations in `compiled.py`). Blind slots, the other recesses with a grammar, are
//! [`super::slots`]'s.
//!
//! Each recess is read once, through lint's port of `section_recess_fields`
//! ([`crate::lint::section_recesses::grammar`] and the readers built on it in
//! [`crate::lint::pockets`] and [`crate::lint::channels`]), so the plan and lint agree on what a
//! recess is. A record no grammar reads stays reported as `dimensions_not_ported` (the planner
//! claims no kind); one read but whose axes lie along no axis of the part is
//! `feature_not_dimensioned`.
//!
//! - **A pocket** (rectangular, edge-open polygonal, obround or rounded rectangle): one callout
//!   `W × L × D DEEP` in the view that looks into it (along its depth), its width and length the
//!   shorter and longer sides of its section, as `_pocket_label` prints it; a pocket whose mouth
//!   is a cylinder states its depth from the cylinder tangent, `DEEP`. The leader goes to a side wall. It is
//!   located from the part's box (draftwright's `datum_xy`) to its centre, or along its length to
//!   its near end when that end is on the box (`pocket_location_reference`), in both directions
//!   across it, in the same view. draftwright draws a z pocket's y location in the side view; the
//!   port keeps both in the view that looks into it (ADR1-6, the maintainer's decision of
//!   2026-10-08 for holes and slot patterns). A direction in which the reference is on the box is
//!   an info `location_on_datum` problem (draftwright's `pocket_location_coincident_with_datum`
//!   omission). An edge-open pocket is not located: its edge fixes it, as in draftwright.
//! - **A hexagonal pocket**: `HEX AF A/F × D DEEP` in the view down its axis, with a leader to its
//!   inscribed circle; identical pockets along one axis opening the same way (away from the box
//!   around their faces) are counted once (`2× HEX …`), as draftwright batches them. One that goes
//!   right through reads `HEX AF A/F THRU`; pieces of it on one axis are one hexagon. Each is
//!   located by its centre, as a pocket is, unless a hole's or the turning axis fixes it.
//!   draftwright locates none and has no through hexagon (the maintainer's decision of
//!   2026-12-24, #661). The height ladder's rungs to a hexagon's own sides are then covered by
//!   its size and centre ([`cover_hex_levels`]).
//! - **A circular seat** (a part-cylindrical channel open at both ends): `øD × L LONG × A° ARC`
//!   in the view along it, the leader to its arc's middle or quarter stations; coaxial seats with the same label
//!   project onto one arc and are counted once (`2× ø…`), as draftwright groups them. Its axis is
//!   located from the part's box to the axis's midpoint along x, y and z
//!   (`seat_location.location.<axis>`): across the seat in the view along it, along it in the
//!   first view that shows its profile. draftwright sends x and z to the front and y to the side
//!   whatever the seat's axis; for a seat along y (the only one on the captured sheets) the two
//!   agree. Coaxial seats share their locations across the axis. A direction in which the axis's
//!   midpoint is on the box is an info `location_on_datum` problem.
//! - **An open channel** (a rectangular U section open along its run): its width, wall to wall at
//!   the mouth, as a linear dimension in the view along the channel (`channel_width.length`).
//!   draftwright draws it only in a base-and-walls construction (quiddity's plates along two axes
//!   or more) on a part with no turned profile (here: no `turned_step` feature, since the bridge
//!   does not read quiddity's turned profiles); otherwise its step ladder owns the recess, which
//!   the port does not plan yet, so the channel stays `dimensions_not_ported`. Its depth and run
//!   are the plates' and the overall extents', as in draftwright.
//!
//! Unified pocket patterns share one callout, pitches and centre locations. Rounded pockets
//! retain four corner-radius measurements through existing blend owners or a shared radius callout. A recess location
//! coinciding with a hole's or slot's is not merged (ARCH0009-6).

use super::envelope::profile_views;
use super::{AXES, Context, Measurement, P3, Planner, Problem, Shape, Want, end_on, key, want_id};
use crate::bridge::Feature;
use crate::bridge::holes::{dir_to_part, principal, to_part};
use crate::lint::section_recesses::{Grammar, grammar, recesses};
use crate::lint::{channels, pockets};

/// Which measured distance defines a cylindrical-mouth pocket's floor.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DepthPresentation {
    TangentDepth,
    FarExtreme,
}

/// Derive the alternative from the recognised cylinder, never the part's bounding box.
fn depth_term(
    cx: &Context,
    f: &Feature,
    geometry: &Feature,
    p: &pockets::Placed,
) -> (&'static str, f64, &'static str) {
    let entry = cx
        .spec
        .dimensions
        .get(&want_id(&f.id, "pocket_width.length"));
    if let Some(presentation) = entry.and_then(|d| d.presentation)
        && let Ok(Grammar::Pocket(local)) = grammar(geometry)
        && let Some((_, radius, on)) = local.mouth
    {
        let floor = local.origin[local.axis] - local.open_sign * local.depth / 2.0;
        let floor_from_axis = local.open_sign * (floor - on[local.axis]);
        return match presentation {
            DepthPresentation::TangentDepth => (
                "pocket_depth_from_tangent.length",
                radius - floor_from_axis,
                "DEEP FROM TANGENT",
            ),
            DepthPresentation::FarExtreme => (
                "pocket_floor_from_far_extreme.length",
                radius + floor_from_axis,
                "FLOOR FROM FAR TANGENT",
            ),
        };
    }
    (
        if p.mouth {
            "pocket_max_depth.length"
        } else {
            "pocket_depth.length"
        },
        p.depth,
        "DEEP",
    )
}

pub(super) const PLANNER: Planner = Planner {
    kinds: &["pocket_pattern"],
    wants,
};

fn not_dimensioned(f: &Feature, why: &str) -> Problem {
    Problem {
        id: format!("p:feature_not_dimensioned:{}", f.id),
        code: "feature_not_dimensioned".into(),
        severity: "warning".into(),
        message: format!(
            "{} is not dimensioned: {why}.",
            crate::wording::capital(&crate::wording::feature(f))
        ),
        subjects: vec![f.id.clone()],
        ..Default::default()
    }
}

pub(super) fn on_datum(a: &crate::model::Analysis, owner: &str, k: usize) -> Problem {
    Problem {
        id: format!("p:location_on_datum:{owner}/{}", AXES[k]),
        code: "location_on_datum".into(),
        severity: "info".into(),
        message: format!(
            "{} is located on the part's {} face, so its {} location measures nothing and is not dimensioned.",
            crate::wording::capital(&crate::wording::feature_id(a, owner)),
            ["left", "front", "bottom"][k],
            AXES[k]
        ),
        subjects: vec![owner.into()],
        ..Default::default()
    }
}

fn words(s: &str) -> Vec<String> {
    s.split(' ').map(String::from).collect()
}

/// A location from the part's box to *at* along *k*, stated in *view* for *owners* (the first
/// names it).
#[allow(clippy::too_many_arguments)]
pub(super) fn location(
    owners: &[&Feature],
    parameter: &str,
    at: P3,
    k: usize,
    lo: f64,
    view: &'static str,
    basis: String,
    units: crate::units::Units,
) -> Want {
    let fmt = |v| crate::dims::fmt_in(v, units);
    let d = at[k] - lo;
    let mut from = at;
    from[k] = lo;
    Want {
        units,
        id: want_id(&owners[0].id, parameter),
        views: vec![view],
        value: d,
        terms: vec![fmt(d)],
        measurements: owners
            .iter()
            .map(|f| Measurement {
                feature: f.id.clone(),
                parameter: parameter.into(),
                value: d,
            })
            .collect(),
        turning: None,
        basis,
        shape: Shape::Linear {
            a: from,
            b: at,
            axis: k,
            a_edge: true,
            b_edge: false,
            order: 1,
        },
    }
}

fn wants(cx: &Context) -> (Vec<Want>, Vec<Problem>) {
    let mut out = Vec::new();
    let mut problems = Vec::new();
    corner_wants(cx, &mut out);
    pattern_wants(cx, &mut out, &mut problems);
    pocket_wants(cx, &mut out, &mut problems);
    hex_wants(cx, &mut out, &mut problems);
    seat_wants(cx, &mut out, &mut problems);
    channel_wants(cx, &mut out, &mut problems);
    (out, problems)
}

fn pocket_wants(cx: &Context, out: &mut Vec<Want>, problems: &mut Vec<Problem>) {
    let fmt = |v| crate::dims::fmt_in(v, cx.spec.units);
    let [lo, _] = cx.analysis.envelope;
    for (f, p) in pockets::placed(cx.analysis) {
        if crate::lint::pocket_patterns::member(cx.analysis, &f.id) {
            continue;
        }
        let p = match p {
            Ok(p) => p,
            Err(why) => {
                problems.push(not_dimensioned(f, &why));
                continue;
            }
        };
        let view = end_on(p.depth_axis);
        let (depth, depth_value, deep) = depth_term(cx, f, f, &p);
        let m = |parameter: &str, value: f64| Measurement {
            feature: f.id.clone(),
            parameter: parameter.into(),
            value,
        };
        let mut terms = vec![fmt(p.width), "×".into(), fmt(p.length), "×".into()];
        terms.push(fmt(depth_value));
        terms.extend(words(deep));
        let wall = |k: usize, s: f64| {
            let mut c = p.centre;
            c[k] += s * 0.5 * if k == p.width_axis { p.width } else { p.length };
            (c, 0.0)
        };
        // Mid-wall anchors alone can box a small pocket's leader between its
        // own two centre-location witnesses. Quarter stations on the proven
        // straight wall leave the solver a real attachment away from that cross.
        let mut sites = vec![
            wall(p.width_axis, -1.0),
            wall(p.width_axis, 1.0),
            wall(p.long_axis, -1.0),
            wall(p.long_axis, 1.0),
        ];
        // Captured bridge drawings retain the matching-axis midpoint contract.
        // Native recognition supplies the additional wall geometry used by the
        // joint solve for newly drawn recesses.
        if cx
            .analysis
            .recognition
            .as_ref()
            .is_some_and(|r| r.recogniser.starts_with("quiddity-rust "))
        {
            // An obround's ends are semicircles of half its width: its walls are straight only
            // between them, and quarter stations past them would lie in air beyond the arc
            // (ARCH0017-6).
            let obround = f
                .parameters
                .get("classification")
                .and_then(|c| c.get("section_shape"))
                .and_then(serde_json::Value::as_str)
                == Some("obround");
            let rounding = p
                .corner_radius
                .unwrap_or(if obround { 0.5 * p.width } else { 0.0 });
            for (normal, tangent, length) in [
                (p.width_axis, p.long_axis, p.length),
                (p.long_axis, p.width_axis, p.width),
            ] {
                let straight = (length * 0.5 - rounding).max(0.0);
                for side in [-1.0, 1.0] {
                    for station in [-0.5, 0.5] {
                        let (mut at, radius) = wall(normal, side);
                        at[tangent] += station * straight;
                        sites.push((at, radius));
                    }
                }
            }
        }
        out.push(Want { units: cx.spec.units,
            id: want_id(&f.id, "pocket_width.length"),
            views: vec![view],
            value: p.width,
            terms,
            measurements: vec![m("pocket_width.length",p.width),m("pocket_length.length",p.length),m(depth,depth_value)],
            turning: None,
            basis: format!(
                "a blind pocket's width, length and {}depth in one callout, in the view that looks into it",
                if depth == "pocket_floor_from_far_extreme.length" {
                    "floor distance from the far cylinder tangent instead of "
                } else if depth == "pocket_depth_from_tangent.length" {
                    "tangent-referenced "
                } else if p.mouth {
                    "greatest (its mouth is a cylinder) "
                } else {
                    ""
                }
            ),
            shape: Shape::Callout { arcs: Vec::new(),
                sites,
            },
        });
        if p.edge_anchored {
            continue;
        }
        let mut at = p.centre;
        let near = (p.lo - lo[p.long_axis]).abs() <= 1e-6;
        at[p.long_axis] = if near { p.lo } else { 0.5 * (p.lo + p.hi) };
        at[p.width_axis] = p.w_center;
        let mut axes = [p.long_axis, p.width_axis];
        if p.depth_axis == 2 {
            axes = [0, 1];
        }
        for k in axes {
            if k == p.width_axis
                && pockets::centred_mouth(cx.analysis, &p)
                && !cx.spec.origin.contains_key(AXES[k])
            {
                problems.push(Problem {
                    id: format!("p:location_on_axis:{}/{}", f.id, AXES[k]),
                    code: "location_on_axis".into(),
                    severity: "info".into(),
                    message: format!(
                        "{} is centred on the turning axis in {}; no tangent location is needed.",
                        crate::wording::capital(&crate::wording::feature(f)),
                        AXES[k]
                    ),
                    subjects: vec![f.id.clone()],
                    ..Default::default()
                });
                continue;
            }
            if (at[k] - lo[k]).abs() <= 1e-6 {
                problems.push(on_datum(cx.analysis, &f.id, k));
                continue;
            }
            let parameter = if p.depth_axis == 2 {
                format!("location_pocket.location.{}", AXES[k])
            } else {
                format!("location_pocket.{}", AXES[k])
            };
            let to = if k == p.long_axis && near {
                "its near end"
            } else {
                "its centre"
            };
            out.push(location(
                &[f],
                &parameter,
                at,
                k,
                lo[k],
                view,
                format!(
                    "a blind pocket located in {} from the part's {} face to {to}, in the view that looks into it",
                    AXES[k],
                    ["left", "front", "bottom"][k]
                ),
             cx.spec.units));
        }
    }
}

fn hex_wants(cx: &Context, out: &mut Vec<Want>, problems: &mut Vec<Problem>) {
    let fmt = |v| crate::dims::fmt_in(v, cx.spec.units);
    let [lo, _] = cx.analysis.envelope;
    // Callouts by axis, the side the pocket opens to (none for a through one), size across flats
    // and depth, in quiddity's order of their first member.
    type Member<'a> = (P3, pockets::Hex<'a>);
    type Key = (usize, Option<i64>, i64, i64);
    let mut groups: Vec<(Key, Vec<Member>)> = Vec::new();
    for h in pockets::hexes(cx.analysis) {
        let (axis, at) = match &h.placed {
            Ok(placed) => *placed,
            Err(why) => {
                problems.push(not_dimensioned(h.feature, why));
                continue;
            }
        };
        let k = if h.through {
            (axis, None, key(h.across_flats), 0)
        } else {
            // It opens away from its faces' box, which lies below its mouth.
            let opens = (at[axis] - h.feature.geometry.position[axis]).signum() as i64;
            (axis, Some(opens), key(h.across_flats), key(h.depth))
        };
        match groups.iter_mut().find(|(g, _)| *g == k) {
            Some((_, members)) => members.push((at, h)),
            None => groups.push((k, vec![(at, h)])),
        }
    }
    for ((axis, ..), members) in groups {
        let first = &members[0].1;
        let view = end_on(axis);
        // The hexagons seen in that view: a through one cut by a gap is one, not one per piece.
        let mut seen: Vec<(P3, Vec<&pockets::Hex>)> = Vec::new();
        for (at, h) in &members {
            let same = |p: &P3| (0..3).all(|k| k == axis || (p[k] - at[k]).abs() < 1e-3);
            match seen.iter_mut().find(|(p, _)| h.through && same(p)) {
                Some((_, pieces)) => pieces.push(h),
                None => seen.push((*at, vec![h])),
            }
        }
        let n = seen.len();
        let mut terms = Vec::new();
        if n > 1 {
            terms.push(format!("{n}×"));
        }
        terms.extend(["HEX".into(), fmt(first.across_flats), "A/F".into()]);
        if first.through {
            terms.push("THRU".into());
        } else {
            terms.extend(["×".into(), fmt(first.depth), "DEEP".into()]);
        }
        let states = if first.through {
            "size across flats"
        } else {
            "size across flats and depth"
        };
        out.push(Want {
            units: cx.spec.units,
            id: want_id(&first.feature.id, "polygon_across_flats.length"),
            views: vec![view],
            value: first.across_flats,
            terms,
            measurements: members
                .iter()
                .flat_map(|(_, h)| {
                    let depth = (!h.through).then_some(("pocket_depth.length", h.depth));
                    std::iter::once(("polygon_across_flats.length", h.across_flats))
                        .chain(depth)
                        .map(|(parameter, value)| Measurement {
                            feature: h.feature.id.clone(),
                            parameter: parameter.into(),
                            value,
                        })
                })
                .collect(),
            turning: None,
            basis: if n > 1 {
                format!(
                    "{n} identical hexagonal pockets along {} are called out once and counted: their {states}, in the view down them",
                    AXES[axis]
                )
            } else {
                format!("a hexagonal pocket's {states} in one callout, in the view down it")
            },
            shape: Shape::Callout {
                arcs: Vec::new(),
                sites: seen
                    .iter()
                    .flat_map(|(at, pieces)| {
                        // A through hexagon has no floor behind it: its leader ends on a wall.
                        let walls = pieces[0]
                            .through
                            .then(|| hex_walls(cx.analysis, pieces[0], *at))
                            .flatten();
                        walls.unwrap_or_else(|| vec![(*at, 0.5 * first.across_flats)])
                    })
                    .collect(),
            },
        });
        for (at, pieces) in &seen {
            if pockets::hex_centre(cx.analysis, axis, *at).is_some() {
                continue;
            }
            let owners: Vec<&Feature> = pieces.iter().map(|h| h.feature).collect();
            for k in (0..3).filter(|&k| k != axis) {
                if (at[k] - lo[k]).abs() <= 1e-6 {
                    problems.push(on_datum(cx.analysis, &owners[0].id, k));
                    continue;
                }
                out.push(location(
                    &owners,
                    &pockets::hex_location(axis, k),
                    *at,
                    k,
                    lo[k],
                    view,
                    format!(
                        "a hexagonal pocket located in {} from the part's {} face to its centre, in the view that looks into it",
                        AXES[k],
                        ["left", "front", "bottom"][k]
                    ),
                    cx.spec.units,
                ));
            }
        }
    }
}

/// The middle of each of *h*'s walls, at the station of its mouth *at*.
fn hex_walls(a: &crate::model::Analysis, h: &pockets::Hex, at: P3) -> Option<Vec<(P3, f64)>> {
    let (axis, _) = h.placed.as_ref().ok()?;
    let s = crate::lint::section_recesses::swept(h.feature).ok()?;
    let frame = crate::bridge::holes::frame(a);
    let corners: Vec<P3> = s
        .boundary
        .iter()
        .map(|([u, v], _)| [0, 1, 2].map(|k| s.origin[k] + u * s.u[k] + v * s.v[k]))
        .map(|p| to_part(&frame, p))
        .collect();
    let n = corners.len();
    Some(
        (0..n)
            .map(|i| {
                let (p, q) = (corners[i], corners[(i + 1) % n]);
                let mut m = [0, 1, 2].map(|k| 0.5 * (p[k] + q[k]));
                m[*axis] = at[*axis];
                (m, 0.0)
            })
            .collect(),
    )
}

/// The faces of the hexagons cut across the part, whose level walls the height ladder would
/// give as steps.
pub(super) fn hex_side_faces(a: &crate::model::Analysis) -> std::collections::BTreeSet<usize> {
    pockets::hexes(a)
        .into_iter()
        .filter(|h| h.placed.as_ref().is_ok_and(|(axis, _)| *axis != 2))
        .flat_map(|h| h.feature.faces.iter().copied())
        .collect()
}

/// The faces supporting the face level at *z*, in the part's coordinates.
pub(super) fn level_faces(a: &crate::model::Analysis, z: f64) -> Vec<usize> {
    a.level_supports
        .iter()
        .filter(|s| (s.z - z).abs() <= 5e-4)
        .flat_map(|s| s.faces.iter().copied())
        .collect()
}

/// Whether *w* is a height ladder rung to a hexagon's own sides: one [`cover_hex_levels`] covers
/// while the hexagon's size and centre are stated, every face at its level a side of a hexagon
/// sunk across the height (#661).
pub(super) fn hex_side_height(analysis: &crate::model::Analysis, w: &Want) -> bool {
    let [m] = &w.measurements[..] else {
        return false;
    };
    let Shape::Linear { b, axis: 2, .. } = &w.shape else {
        return false;
    };
    if m.feature != "step_level" || !m.parameter.starts_with("step_height.length.") {
        return false;
    }
    let faces = level_faces(analysis, b[2]);
    if faces.is_empty() {
        return false;
    }
    let hexes: Vec<&Feature> = pockets::hexes(analysis)
        .into_iter()
        .filter(|h| matches!(h.placed, Ok((axis, _)) if axis != 2))
        .map(|h| h.feature)
        .collect();
    faces
        .iter()
        .all(|face| hexes.iter().any(|f| f.faces.contains(face)))
}

fn is_reference(d: &crate::model::DimensionSpec) -> bool {
    d.style == Some(crate::label_text::Style::Reference)
}

/// Whether a reference style brings heights to a hexagon's sides back. It then changes what is
/// drawn, not only a label, and the unedited layout has no room for them.
pub(crate) fn reference_adds_heights(
    analysis: &crate::model::Analysis,
    spec: &crate::model::Spec,
) -> bool {
    if !spec.dimensions.values().any(is_reference) || pockets::hexes(analysis).is_empty() {
        return false;
    }
    let (planned, ..) = super::pmi_policy::wants(analysis, spec);
    let covered = |spec: &crate::model::Spec| {
        let mut kept: Vec<Kept> = planned
            .iter()
            .filter(|w| spec.dimensions.get(&w.id).is_none_or(|d| !d.omit))
            .map(|w| {
                let default = !spec.dimensions.contains_key(&w.id);
                (w.clone(), default, w.views.first().copied(), Vec::new())
            })
            .collect();
        let mut omitted = Vec::new();
        cover_hex_levels_of(
            analysis,
            spec,
            &planned,
            &Default::default(),
            &mut kept,
            &mut omitted,
        );
        omitted.len()
    };
    let mut plain = spec.clone();
    for d in plain.dimensions.values_mut().filter(|d| is_reference(d)) {
        d.style = None;
    }
    covered(&plain) > covered(spec)
}

/// The height ladder's rungs that only reach a hexagon's own sides are covered by its size across
/// flats and its centre: a reader measures neither side (#661). Only while the size and both
/// coordinates of the centre are kept, the hexagon's own or those of the hole on its axis;
/// leaving any out or making it a reference value brings the rungs back, as does a Spec entry for
/// the rung itself. An item a hole table took (*excluded*) is on the drawing too, as is one a
/// quick edit keeps as it was, unless the Spec leaves it out.
pub(super) fn cover_hex_levels(
    analysis: &crate::model::Analysis,
    spec: &crate::model::Spec,
    excluded: &std::collections::BTreeSet<String>,
    kept: &mut Vec<Kept>,
    omitted: &mut Vec<super::Omitted>,
) {
    if pockets::hexes(analysis).is_empty() {
        return;
    }
    let (planned, ..) = super::pmi_policy::wants(analysis, spec);
    let unshown = crate::incremental::unshown();
    let shown = excluded.difference(&unshown).cloned().collect();
    cover_hex_levels_of(analysis, spec, &planned, &shown, kept, omitted);
}

/// [`cover_hex_levels`] against everything the part's plan would state, *planned*.
fn cover_hex_levels_of(
    analysis: &crate::model::Analysis,
    spec: &crate::model::Spec,
    planned: &[Want],
    excluded: &std::collections::BTreeSet<String>,
    kept: &mut Vec<Kept>,
    omitted: &mut Vec<super::Omitted>,
) {
    let hexes: Vec<(&Feature, usize, P3)> = pockets::hexes(analysis)
        .into_iter()
        .filter_map(|h| h.placed.ok().map(|(axis, at)| (h.feature, axis, at)))
        .filter(|(_, axis, _)| *axis != 2)
        .collect();
    if hexes.is_empty() {
        return;
    }
    // A reference value is for information only, so it takes no height's place.
    let information = |w: &&Want| spec.dimensions.get(&w.id).is_some_and(is_reference);
    let states = |feature: &str, parameter: &str| {
        kept.iter()
            .filter_map(|(w, _, view, _)| view.map(|_| w))
            .chain(planned.iter().filter(|w| excluded.contains(&w.id)))
            .filter(|w| !information(w))
            .find(|w| {
                w.measurements
                    .iter()
                    .any(|m| m.feature == feature && m.parameter == parameter)
            })
            .map(|w| w.id.clone())
    };
    let frame = crate::bridge::holes::frame(analysis);
    let holes = crate::bridge::holes::read(analysis);
    // A hole pattern places its members by its own location and all of its spacing: each pitch,
    // or a bolt circle's diameter when at least one hole lies on its horizontal or vertical
    // centre line (otherwise the drawing states no start angle).
    let spaced = |pattern: &crate::bridge::HolePattern, axis: usize| {
        if pattern.arrangement == "bolt_circle" {
            let centre = crate::bridge::holes::point(pattern.parameters.get("center"))
                .map(|p| to_part(&frame, p))?;
            let on_axis = pattern.members.iter().any(|id| {
                holes
                    .iter()
                    .find(|(f, _)| &f.id == id)
                    .and_then(|(_, h)| h.as_ref().ok())
                    .is_some_and(|h| {
                        (0..3).any(|k| k != axis && (h.at[k] - centre[k]).abs() <= 1e-3)
                    })
            });
            if !on_axis {
                return None;
            }
        }
        let spacing = |m: &&Measurement| {
            m.feature == pattern.id
                && (m.parameter.contains("pitch") || m.parameter == "bolt_circle.diameter")
        };
        let wanted: Vec<_> = planned
            .iter()
            .flat_map(|w| w.measurements.iter().filter(spacing))
            .collect();
        (!wanted.is_empty())
            .then(|| {
                wanted
                    .into_iter()
                    .map(|m| states(&pattern.id, &m.parameter))
                    .collect::<Option<Vec<_>>>()
            })
            .flatten()
    };
    let [lo, hi] = analysis.envelope;
    // The items stating a hexagon's size and, all of it, its centre.
    let stated = |f: &Feature, axis: usize, at: P3| -> Option<Vec<String>> {
        let mut by = vec![states(&f.id, "polygon_across_flats.length")?];
        let centre = pockets::hex_centre(analysis, axis, at);
        if centre == Some(pockets::HexCentre::Turning) {
            return Some(by);
        }
        for k in (0..3).filter(|&k| k != axis) {
            let along = format!("location.length.{}", AXES[k]);
            match &centre {
                Some(pockets::HexCentre::Hole(id)) => {
                    if let Some(own) = states(id, &along) {
                        by.push(own);
                        continue;
                    }
                    let pattern = analysis.recognition.as_ref().and_then(|r| {
                        r.patterns
                            .iter()
                            .find(|p| p.members.iter().any(|m| m == id))
                    })?;
                    by.push(states(&pattern.id, &along)?);
                    by.extend(spaced(pattern, axis)?);
                }
                _ if [lo[k], hi[k]]
                    .iter()
                    .any(|face| (at[k] - face).abs() <= 1e-6) =>
                {
                    by.extend(states(&f.id, &pockets::hex_location(axis, k)));
                }
                _ => by.push(states(&f.id, &pockets::hex_location(axis, k))?),
            }
        }
        Some(by)
    };
    let explicit = |w: &Want, default: bool| {
        !default
            && !(spec.dimension_source == crate::model::DimensionSource::Authored
                && spec.dimensions.get(&w.id) == Some(&crate::model::DimensionSpec::default()))
    };
    let mut gone = std::collections::BTreeMap::new();
    for (i, (w, default, ..)) in kept.iter().enumerate() {
        let [m] = &w.measurements[..] else { continue };
        // The rung's own level is its far end, whichever origin it is measured from.
        let Shape::Linear { b, axis: 2, .. } = &w.shape else {
            continue;
        };
        if explicit(w, *default)
            || m.feature != "step_level"
            || !m.parameter.starts_with("step_height.length.")
        {
            continue;
        }
        // Every face at this height is some stated hexagon's side.
        let owners: Option<Vec<Vec<String>>> = level_faces(analysis, b[2])
            .iter()
            .map(|face| {
                let (f, axis, at) = hexes.iter().find(|(f, ..)| f.faces.contains(face))?;
                stated(f, *axis, *at)
            })
            .collect();
        let mut by: Vec<String> = Vec::new();
        for id in owners.into_iter().flatten().flatten() {
            if !by.contains(&id) {
                by.push(id);
            }
        }
        if !by.is_empty() {
            gone.insert(i, by);
        }
    }
    let mut i = 0;
    kept.retain(|(w, ..)| {
        let by = gone.remove(&i);
        i += 1;
        let Some(by) = by else { return true };
        omitted.push(super::Omitted {
            id: w.id.clone(),
            label: w.terms.join(" "),
            basis: format!(
                "conveyed by {}: this height only reaches a hexagon's own side, which its size across flats and its centre state; dependencies: {}",
                by[0],
                by.join(", ")
            ),
            state: crate::items::State::Covered { by: by[0].clone() },
        });
        false
    });
}

fn seat_wants(cx: &Context, out: &mut Vec<Want>, problems: &mut Vec<Problem>) {
    let fmt = |v| crate::dims::fmt_in(v, cx.spec.units);
    let [lo, _] = cx.analysis.envelope;
    // Coaxial seats with one label, by axis, the axis's position across it and the label's
    // values, in quiddity's order of their first member.
    type Key = (usize, [i64; 3], [i64; 3]);
    let mut groups: Vec<(Key, Vec<channels::Seat>)> = Vec::new();
    for (f, s) in channels::seats(cx.analysis) {
        let s = match s {
            Ok(s) => s,
            Err(why) => {
                problems.push(not_dimensioned(f, &why));
                continue;
            }
        };
        let k = s.run_axis;
        let across = [0, 1, 2].map(|j| if j == k { 0 } else { key(s.centre[j]) });
        let sizes = [key(2.0 * s.radius), key(s.length), key(s.sweep)];
        match groups.iter_mut().find(|(g, _)| *g == (k, across, sizes)) {
            Some((_, members)) => members.push(s),
            None => groups.push(((k, across, sizes), vec![s])),
        }
    }
    for ((axis, ..), members) in groups {
        let first = &members[0];
        let view = end_on(axis);
        let n = members.len();
        let mut terms = Vec::new();
        if n > 1 {
            terms.push(format!("{n}×"));
        }
        let diameter = 2.0 * first.radius;
        terms.extend([format!("ø{}", fmt(diameter)), "×".into(), fmt(first.length)]);
        terms.extend([
            "LONG".into(),
            "×".into(),
            format!("{}°", super::fmt(first.sweep)),
        ]);
        terms.push("ARC".into());
        out.push(Want { units: cx.spec.units,
id: want_id(&first.feature.id, "seat_diameter.diameter"),
            views: vec![view],
            value: diameter,
            terms,
            measurements: members
                .iter()
                .flat_map(|s| {
                    [
                        ("seat_diameter.diameter", 2.0 * s.radius),
                        ("seat_run.length", s.length),
                        ("seat_sweep.angle", s.sweep),
                    ]
                    .map(|(parameter, value)| Measurement {
                        feature: s.feature.id.clone(),
                        parameter: parameter.into(),
                        value,
                    })
                })
                .collect(),
            turning: None,
            basis: if n > 1 {
                format!(
                    "{n} coaxial circular seats with one label project onto one arc: called out once and counted, their diameter, run and swept angle, in the view along {}",
                    AXES[axis]
                )
            } else {
                "a circular seat's diameter, run and swept angle in one callout, in the view along it"
                    .into()
            },
            shape: Shape::Callout { arcs: Vec::new(),
                sites: members.iter().flat_map(|s| {
                    // All stations are on the measured arc, away from its open
                    // ends. A fixed midpoint can force a new seat leader across
                    // an existing datum tower even when a quarter is clear.
                    let axes: Vec<_> = (0..3).filter(|k| *k != s.run_axis).collect();
                    let (u, v) = (axes[0], axes[1]);
                    let radial = [s.anchor[u] - s.centre[u], s.anchor[v] - s.centre[v]];
                    [0.0_f64, -0.25, 0.25].map(|fraction| {
                        let (sin, cos) = (fraction * s.sweep.to_radians()).sin_cos();
                        let mut point = s.anchor;
                        point[u] = s.centre[u] + cos * radial[0] - sin * radial[1];
                        point[v] = s.centre[v] + sin * radial[0] + cos * radial[1];
                        (point, 0.0)
                    })
                }).collect(),
            },
        });
        let owners: Vec<&Feature> = members.iter().map(|s| s.feature).collect();
        let face = |k: usize| ["left", "front", "bottom"][k];
        for k in (0..3).filter(|&k| k != axis) {
            if (first.centre[k] - lo[k]).abs() <= 1e-9 {
                problems.push(on_datum(cx.analysis, &first.feature.id, k));
                continue;
            }
            let mut located = location(
                &owners,
                &format!("seat_location.location.{}", AXES[k]),
                first.centre,
                k,
                lo[k],
                view,
                format!(
                    "a circular seat's axis located in {} from the part's {} face, in the view along it{}",
                    AXES[k],
                    face(k),
                    if n > 1 {
                        "; one dimension serves every coaxial seat"
                    } else {
                        ""
                    }
                ),
                cx.spec.units,
            );
            if cx
                .analysis
                .recognition
                .as_ref()
                .is_some_and(|r| r.recogniser.starts_with("quiddity-rust "))
            {
                // The axis coordinate is also visible in the other orthogonal
                // profile. Prefer the opening view, but let a joint held-ink
                // solve use that profile when its existing bands are clearer.
                for candidate in profile_views(k) {
                    if !located.views.contains(&candidate) {
                        located.views.push(candidate);
                    }
                }
            }
            out.push(located);
        }
        let along = profile_views(axis)[0];
        for s in &members {
            if (s.centre[axis] - lo[axis]).abs() <= 1e-9 {
                problems.push(on_datum(cx.analysis, &s.feature.id, axis));
                continue;
            }
            let mut located = location(
                &[s.feature],
                &format!("seat_location.location.{}", AXES[axis]),
                s.centre,
                axis,
                lo[axis],
                along,
                format!(
                    "a circular seat located along its axis ({}) from the part's {} face to the axis's midpoint, in a view that shows its profile",
                    AXES[axis],
                    face(axis)
                ),
                cx.spec.units,
            );
            if cx
                .analysis
                .recognition
                .as_ref()
                .is_some_and(|r| r.recogniser.starts_with("quiddity-rust "))
            {
                located.views = profile_views(axis).to_vec();
            }
            out.push(located);
        }
    }
}

/// A channel in the part's frame: the axes it runs along and spans across, its width, and its
/// walls' coordinates across it with the middle of its mouth.
struct Channel<'a> {
    feature: &'a Feature,
    run: usize,
    wide: usize,
    width: f64,
    walls: [f64; 2],
    mouth: P3,
}

/// *f*'s channel (`section_recess_fields`' channel), or why it cannot be dimensioned.
fn channel<'a>(
    f: &'a Feature,
    c: &crate::lint::section_recesses::Channel,
    frame: &[[f64; 3]; 4],
) -> Result<Channel<'a>, String> {
    let world = |k: usize| {
        let mut e = [0.0; 3];
        e[k] = 1.0;
        principal(dir_to_part(frame, e))
    };
    let deep = 3 - c.axis - c.width_axis;
    let (Some(run), Some(wide)) = (world(c.axis), world(c.width_axis)) else {
        return Err("its axes lie along no axes of the part".into());
    };
    let mut mouth = c.origin;
    mouth[deep] = if c.open_sign > 0.0 { c.d_hi } else { c.d_lo };
    let mouth = to_part(frame, mouth);
    let half = 0.5 * c.width;
    Ok(Channel {
        feature: f,
        run,
        wide,
        width: c.width,
        walls: [mouth[wide] - half, mouth[wide] + half],
        mouth,
    })
}

fn channel_wants(cx: &Context, out: &mut Vec<Want>, problems: &mut Vec<Problem>) {
    let fmt = |v| crate::dims::fmt_in(v, cx.spec.units);
    let analysis = cx.analysis;
    // draftwright's `_append_primary_feature_families`: channels are drawn only for a
    // base-and-walls construction with no turned profile.
    if !channels::multi_axis(analysis) || analysis.features.iter().any(|f| f.kind == "turned_step")
    {
        return;
    }
    let frame = crate::bridge::holes::frame(analysis);
    for f in recesses(analysis) {
        let Ok(Grammar::Channel(c)) = grammar(f) else {
            continue;
        };
        let c = match channel(f, &c, &frame) {
            Ok(c) => c,
            Err(why) => {
                problems.push(not_dimensioned(f, &why));
                continue;
            }
        };
        let view = end_on(c.run);
        let wall = |w: f64| {
            let mut p = c.mouth;
            p[c.wide] = w;
            p
        };
        out.push(Want { units: cx.spec.units,
            id: want_id(&c.feature.id, "channel_width.length"),
            views: vec![view],
            value: c.width,
            terms: vec![fmt(c.width)],
            measurements: vec![Measurement {
                feature: c.feature.id.clone(),
                parameter: "channel_width.length".into(),
                value: c.width,
            }],
            turning: None,
            basis: "an open channel's width, wall to wall at its mouth, in the view along it (its depth and run are the plates' and the overall extents')".into(),
            shape: Shape::Linear {
                a: wall(c.walls[0]),
                b: wall(c.walls[1]),
                axis: c.wide,
                a_edge: false,
                b_edge: false,
                order: 0,
            },
        });
    }
}

fn pattern_wants(cx: &Context, out: &mut Vec<Want>, problems: &mut Vec<Problem>) {
    let fmt = |v| crate::dims::fmt_in(v, cx.spec.units);
    for f in cx
        .analysis
        .features
        .iter()
        .filter(|f| f.kind == "pocket_pattern")
    {
        let group = match crate::lint::pocket_patterns::read(cx.analysis, f) {
            Ok(p) => p,
            Err(why) => {
                problems.push(not_dimensioned(f, &why));
                continue;
            }
        };
        let p = &group.pocket;
        let view = end_on(p.depth_axis);
        let count = group.members.len();
        let mut term = depth_term(cx, f, group.members[0], p);
        if group.members.iter().any(|member| {
            let other = depth_term(cx, f, member, p);
            other.0 != term.0 || (other.1 - term.1).abs() > 1e-6
        }) {
            // A single grouped term cannot state different floor distances.
            term = (
                if p.mouth {
                    "pocket_max_depth.length"
                } else {
                    "pocket_depth.length"
                },
                p.depth,
                "DEEP",
            );
        }
        let (depth, depth_value, deep) = term;
        let mut terms = vec![
            format!("{count}×"),
            fmt(p.width),
            "×".into(),
            fmt(p.length),
            "×".into(),
            fmt(depth_value),
        ];
        terms.extend(words(deep));
        let mut measurements = Vec::new();
        let mut sites = Vec::new();
        let placed = pockets::placed(cx.analysis);
        for owner in std::iter::once(f).chain(group.members.iter().copied()) {
            for (parameter, value) in [
                ("pocket_width.length", p.width),
                ("pocket_length.length", p.length),
                (depth, depth_value),
            ] {
                measurements.push(Measurement {
                    feature: owner.id.clone(),
                    parameter: parameter.into(),
                    value,
                });
            }
            if let Some((_, Ok(q))) = placed.iter().find(|(g, _)| g.id == owner.id) {
                for sign in [-1.0, 1.0] {
                    let mut c = q.centre;
                    c[q.width_axis] += sign * q.width / 2.0;
                    sites.push((c, 0.0));
                }
            }
        }
        measurements.push(Measurement {
            feature: f.id.clone(),
            parameter: "grouping.count".into(),
            value: count as f64,
        });
        out.push(Want {
            units: cx.spec.units,
            id: want_id(&f.id, "pocket_width.length"),
            views: vec![view],
            value: p.width,
            terms,
            measurements,
            turning: None,
            basis:
                "one count and size/depth callout for identical recognised pocket-pattern members"
                    .into(),
            shape: Shape::Callout {
                sites,
                arcs: Vec::new(),
            },
        });
        for (parameter, axis, pitch, intervals, at) in group.pitches {
            let mut b = at;
            b[axis] += pitch;
            out.push(Want {
                units: cx.spec.units,
                id: want_id(&f.id, &parameter),
                views: vec![view],
                value: pitch,
                terms: vec![format!("{intervals}× {}", fmt(pitch))],
                measurements: vec![Measurement {
                    feature: f.id.clone(),
                    parameter,
                    value: pitch,
                }],
                turning: None,
                basis: "the recognised pocket pattern's pitch, counted across its intervals".into(),
                shape: Shape::Linear {
                    a: at,
                    b,
                    axis,
                    a_edge: false,
                    b_edge: false,
                    order: 0,
                },
            });
        }
        for k in [p.long_axis, p.width_axis] {
            if (group.centre[k] - cx.analysis.envelope[0][k]).abs() <= 1e-6 {
                problems.push(on_datum(cx.analysis, &f.id, k));
                continue;
            }
            out.push(location(
                &[f],
                &format!("location_pocket_pattern.location.{}", AXES[k]),
                group.centre,
                k,
                cx.analysis.envelope[0][k],
                view,
                "the pocket pattern's centre located from the part's datum".into(),
                cx.spec.units,
            ));
        }
    }
}

/// Equal corners share ink while retaining four independent requirements per occurrence.
type CornerGroup<'a> = (usize, f64, Vec<(&'a Feature, &'a pockets::Placed)>);

fn corner_wants(cx: &Context, out: &mut Vec<Want>) {
    let fmt = |v| crate::dims::fmt_in(v, cx.spec.units);
    let placed = pockets::placed(cx.analysis);
    let mut groups: Vec<CornerGroup> = Vec::new();
    for (f, p) in &placed {
        if let Ok(p) = p
            && let Some(r) = p.corner_radius
        {
            if !crate::lint::pocket_patterns::member(cx.analysis, &f.id)
                && !pockets::corner_blends(cx.analysis, f, p).is_empty()
            {
                continue;
            }
            if let Some((_, _, members)) = groups
                .iter_mut()
                .find(|(axis, radius, _)| *axis == p.depth_axis && (*radius - r).abs() < 1e-6)
            {
                members.push((f, p));
            } else {
                groups.push((p.depth_axis, r, vec![(f, p)]));
            }
        }
    }
    for (axis, r, members) in groups {
        let count = members.len() * 4;
        let mut measurements = Vec::new();
        let mut sites = Vec::new();
        for (f, p) in &members {
            measurements.extend(
                pockets::corner_blends(cx.analysis, f, p)
                    .into_iter()
                    .map(|f| Measurement {
                        feature: f.id.clone(),
                        parameter: "blend.radius".into(),
                        value: r,
                    }),
            );
            for (corner, (u, v)) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)]
                .into_iter()
                .enumerate()
            {
                measurements.push(Measurement {
                    feature: f.id.clone(),
                    parameter: format!("pocket_corner_radius.radius.{corner}"),
                    value: r,
                });
                let mut at = p.centre;
                at[p.width_axis] += u * (p.width / 2.0 - r + r / std::f64::consts::SQRT_2);
                at[p.long_axis] += v * (p.length / 2.0 - r + r / std::f64::consts::SQRT_2);
                sites.push((at, 0.0));
            }
        }
        out.push(Want {
            units: cx.spec.units,
            id: want_id(&members[0].0.id, "pocket_corner_radius.radius"),
            views: vec![end_on(axis)],
            value: r,
            terms: vec![format!("{count}×"), format!("R{}", fmt(r))],
            measurements,
            turning: None,
            basis: "each rounded pocket retains four equal tangent corner-radius requirements"
                .into(),
            shape: Shape::Callout {
                sites,
                arcs: Vec::new(),
            },
        });
    }
}

type Kept<'a> = (Want, bool, Option<&'a str>, Vec<&'static str>);

/// A recess location coincident with an existing dimension of the same datum span
/// needs one carrier. Keep every exact measurement claim and an explicit covered ledger row.
pub(super) fn consolidate<'a>(
    analysis: &crate::model::Analysis,
    kept: &mut Vec<Kept<'a>>,
    given: &mut Vec<Vec<String>>,
    omitted: &mut Vec<super::Omitted>,
) {
    // Identical, independently located seats in one projection use one counted
    // form callout. Keep every diameter/run/sweep claim and all real attachment
    // stations; their individual axis locations are consolidated separately.
    let seat_form = |k: &Kept<'a>| {
        let w = &k.0;
        let first = w.measurements.first()?;
        if first.parameter != "seat_diameter.diameter" {
            return None;
        }
        let form = [
            "seat_diameter.diameter",
            "seat_run.length",
            "seat_sweep.angle",
        ]
        .map(|parameter| {
            w.measurements
                .iter()
                .find(|m| m.parameter == parameter)
                .map(|m| m.value)
        });
        Some((k.2.unwrap_or(w.views[0]), form))
    };
    let mut seat_gone = std::collections::BTreeSet::new();
    for i in 0..kept.len() {
        let Some(form) = seat_form(&kept[i]) else {
            continue;
        };
        if seat_gone.contains(&i) {
            continue;
        }
        let peers: Vec<_> = (i + 1..kept.len())
            .filter(|&j| {
                !seat_gone.contains(&j)
                    && seat_form(&kept[j]).is_some_and(|other| {
                        other.0 == form.0
                            && other.1.iter().zip(form.1).all(|(a, b)| {
                                a.zip(b).is_some_and(|(a, b)| {
                                    (a - b).abs() <= crate::lint::redundancy::TOL
                                })
                            })
                    })
                    && kept[i].0.terms == kept[j].0.terms
                    && given[i] == given[j]
            })
            .collect();
        for j in peers {
            let claims = kept[j].0.measurements.clone();
            kept[i].0.measurements.extend(claims);
            let more = match &kept[j].0.shape {
                Shape::Callout { sites, .. } => sites.clone(),
                _ => Vec::new(),
            };
            if let Shape::Callout { sites, .. } = &mut kept[i].0.shape {
                sites.extend(more);
            }
            let by = kept[i].0.id.clone();
            omitted.push(super::Omitted {
                id: kept[j].0.id.clone(), label: kept[j].0.terms.join(" "),
                basis: format!("conveyed by {by}: identical located seats in one projection, explicitly counted"),
                state: crate::items::State::Covered { by },
            });
            seat_gone.insert(j);
        }
        let count = kept[i]
            .0
            .measurements
            .iter()
            .map(|m| &m.feature)
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        if count > 1 {
            if kept[i].0.terms.first().is_some_and(|t| t.ends_with('×')) {
                kept[i].0.terms.remove(0);
            }
            kept[i].0.terms.insert(0, format!("{count}×"));
            kept[i].0.basis += "; identical seats share one counted form statement, retaining every diameter, run, sweep and axis location";
        }
    }
    let mut index = 0;
    kept.retain(|_| {
        let keep = !seat_gone.contains(&index);
        index += 1;
        keep
    });
    let mut index = 0;
    given.retain(|_| {
        let keep = !seat_gone.contains(&index);
        index += 1;
        keep
    });
    // Equal channel widths in one projection can share a counted size statement.
    // Their stations remain fixed by the wall scheme; retain every independent
    // width claim and the covered IDs for edits and completeness.
    let channel = |k: &Kept<'a>| {
        let m = k.0.measurements.first()?;
        if m.parameter != "channel_width.length" {
            return None;
        }
        match k.0.shape {
            Shape::Linear { axis, .. } => Some((k.2.unwrap_or(k.0.views[0]), axis)),
            _ => None,
        }
    };
    let mut channel_gone = std::collections::BTreeSet::new();
    for i in 0..kept.len() {
        let Some(key) = channel(&kept[i]) else {
            continue;
        };
        if channel_gone.contains(&i) {
            continue;
        }
        let peers: Vec<_> = (i + 1..kept.len())
            .filter(|&j| {
                channel(&kept[j]) == Some(key)
                    && !channel_gone.contains(&j)
                    && (kept[i].0.value - kept[j].0.value).abs() <= crate::lint::redundancy::TOL
                    && kept[i].0.terms == kept[j].0.terms
                    && given[i] == given[j]
            })
            .collect();
        let count = peers.len() + 1;
        for j in peers {
            let claims = kept[j].0.measurements.clone();
            kept[i].0.measurements.extend(claims);
            let by = kept[i].0.id.clone();
            omitted.push(super::Omitted {
                id: kept[j].0.id.clone(), label: kept[j].0.terms.join(" "),
                basis: format!("conveyed by {by}: equal channel widths in the same projection, explicitly counted"),
                state: crate::items::State::Covered { by },
            });
            channel_gone.insert(j);
        }
        if count > 1 {
            kept[i].0.terms.insert(0, format!("{count}×"));
            kept[i].0.basis += "; equal channel widths share one counted statement, retaining each width measurement";
        }
    }
    let mut index = 0;
    kept.retain(|_| {
        let keep = !channel_gone.contains(&index);
        index += 1;
        keep
    });
    let mut index = 0;
    given.retain(|_| {
        let keep = !channel_gone.contains(&index);
        index += 1;
        keep
    });
    let recess_location = |w: &Want| {
        w.measurements.first().is_some_and(|m| {
            m.parameter.starts_with("seat_location.")
                || m.parameter.starts_with("location_pocket.")
                || m.parameter.starts_with("location_pocket_pattern.")
        })
    };
    let span = |k: &Kept<'a>| match k.0.shape {
        Shape::Linear { a, b, axis, .. } => {
            Some((k.2.unwrap_or(k.0.views[0]), axis, a[axis], b[axis]))
        }
        _ => None,
    };
    let order: Vec<_> = kept
        .iter()
        .map(|k| super::presentation_id(analysis, &k.0))
        .collect();
    let mut gone = std::collections::BTreeSet::new();
    for i in 0..kept.len() {
        if gone.contains(&i) || !recess_location(&kept[i].0) {
            continue;
        }
        let Some(s) = span(&kept[i]) else { continue };
        let winner = (0..kept.len())
            .filter(|&j| j != i && !gone.contains(&j))
            // Hole and slot locations have independent point identities and table cells.
            // A coincident distance must not turn their pure location carrier into a
            // mixed recess statement (ARCH0009-6).
            .filter(|&j| {
                !kept[j].0.measurements.iter().any(|m| {
                    m.feature.starts_with("f:hole:")
                        || m.feature.starts_with("f:hole_pattern:")
                        || m.feature.starts_with("f:slot:")
                        || m.feature.starts_with("f:oriented_slot:")
                })
            })
            .filter(|&j| !recess_location(&kept[j].0) || order[j] < order[i])
            .filter(|&j| {
                span(&kept[j]).is_some_and(|t| {
                    s.0 == t.0
                        && s.1 == t.1
                        && (s.2 - t.2).abs() <= crate::lint::redundancy::TOL
                        && (s.3 - t.3).abs() <= crate::lint::redundancy::TOL
                }) && carries(&kept[j].0.terms, &kept[i].0)
                    && given[i] == given[j]
            })
            .min_by_key(|&j| (!kept[j].0.id.starts_with("d:envelope/"), order[j].clone()));
        if let Some(j) = winner {
            let claims = kept[i].0.measurements.clone();
            for m in claims {
                if !kept[j].0.measurements.contains(&m) {
                    kept[j].0.measurements.push(m);
                }
            }
            let by = kept[j].0.id.clone();
            omitted.push(super::Omitted {id:kept[i].0.id.clone(),label:kept[i].0.terms.join(" "),
                basis:format!("conveyed by {by}: the same recess datum span in the same view, with the same approved label"),
                state:crate::items::State::Covered {by}});
            gone.insert(i);
        }
    }
    let mut i = 0;
    kept.retain(|_| {
        let keep = !gone.contains(&i);
        i += 1;
        keep
    });
    let mut i = 0;
    given.retain(|_| {
        let keep = !gone.contains(&i);
        i += 1;
        keep
    });
}

/// Whether a carrier labelled *terms* states recess location *w* too: the same text, or one plain
/// size that prints *w*'s value as lint reads it (ftc09's ladder rung prints its modelled
/// 128.100003 as `128.100`, which states the seat's recorded 128.1: one station, one owner).
fn carries(terms: &[String], w: &Want) -> bool {
    terms == w.terms.as_slice()
        || matches!((terms, w.terms.as_slice()), ([t], [own])
            if t.parse::<f64>().is_ok() && own.parse::<f64>().is_ok()
                && crate::lint::holes::states(t, w.value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lint::paired_ramp_steps::tests::part;
    use crate::lint::section_recesses::tests::{Z, recess};

    fn planned(a: &crate::model::Analysis) -> (Vec<Want>, Vec<Problem>) {
        let frame = super::super::QFrame(a.recognition.as_ref().unwrap().frame);
        let cx = Context {
            spec: &Default::default(),
            analysis: a,
            turned: None,
            frame,
        };
        wants(&cx)
    }

    #[test]
    fn circular_seat_inches_convert_lengths_but_keep_the_sweep_in_degrees() {
        let arc = [([-12.7, -5.38988], -1.0), ([12.7, -5.38988], 0.0)];
        let r = recess(
            "channel",
            "circular",
            [[20., 30., 6.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            [0., 25.4],
            [true, true],
            false,
            &arc,
        );
        let a = part("section_recess", r);
        for (units, expected) in [
            (crate::units::Units::Mm, "ø25.4 × 25.4 LONG × 180° ARC"),
            (crate::units::Units::In, "ø1.000 × 1.000 LONG × 180° ARC"),
        ] {
            let spec = crate::model::Spec {
                units,
                ..Default::default()
            };
            let cx = Context {
                analysis: &a,
                spec: &spec,
                frame: super::super::QFrame(a.recognition.as_ref().unwrap().frame),
                turned: None,
            };
            let (wants, problems) = wants(&cx);
            assert!(problems.is_empty(), "{problems:?}");
            let seat = wants
                .iter()
                .find(|w| {
                    w.measurements
                        .iter()
                        .any(|m| m.parameter == "seat_sweep.angle")
                })
                .unwrap();
            assert_eq!(seat.terms.join(" "), expected);
            assert_eq!(
                seat.measurements
                    .iter()
                    .find(|m| m.parameter == "seat_sweep.angle")
                    .unwrap()
                    .value,
                180.
            );
        }
    }

    #[test]
    fn centred_pockets_skip_tangent_locations_only_with_cylindrical_mouth_evidence() {
        let rect = [
            ([-5., -3.], 0.),
            ([5., -3.], 0.),
            ([5., 3.], 0.),
            ([-5., 3.], 0.),
        ];
        for mouth in [false, true] {
            let mut r = recess(
                "pocket",
                "rectangular",
                [[50., 50., 0.], Z[1], Z[2], Z[3]],
                [0., 10.],
                [false, true],
                true,
                &rect,
            );
            if mouth {
                r["geometry"]["ends"]["high"]["surface"] = serde_json::json!({"type":"cylinder", "axis_point":[0.,0.,0.], "axis_direction":[1.,0.], "radius":10., "branch":"positive"});
            }
            let mut a = part("section_recess", r);
            let (_, placed) = pockets::placed(&a).into_iter().next().unwrap();
            let p = placed.unwrap();
            // Use the same carrying turned-band evidence as production lint.
            let mut on = p.centre;
            on[p.depth_axis] = 0.;
            let mut band = a.features[0].clone();
            band.id = "f:turned_step:1".into();
            band.kind = "turned_step".into();
            band.parameters = serde_json::json!({"axis":"x","lo":45.,"hi":55.,"diameter":20.,"profile":{"axis_origin":on}}).as_object().unwrap().clone();
            a.features.push(band);
            let (w, _) = planned(&a);
            let required = pockets::wanted(&a)
                .iter()
                .any(|r| r.parameter.ends_with("location.y"));
            assert_eq!(required, !mouth);
            assert_eq!(
                w.iter()
                    .any(|w| w.id.ends_with("location_pocket.location.y")),
                required
            );
        }
    }

    /// A rectangular pocket 10 × 6 along z whose mouth is a cylinder along x (radius 10, its
    /// crest 10 above the floor): its depth is from the tangent, `DEEP`.
    #[test]
    fn a_pocket_with_a_cylindrical_mouth_states_its_greatest_depth() {
        let rect = [
            ([-5.0, -3.0], 0.0),
            ([5.0, -3.0], 0.0),
            ([5.0, 3.0], 0.0),
            ([-5.0, 3.0], 0.0),
        ];
        let mut r = recess(
            "pocket",
            "rectangular",
            [[50.0, 50.0, 0.0], Z[1], Z[2], Z[3]],
            [0.0, 10.0],
            [false, true],
            true,
            &rect,
        );
        r["geometry"]["ends"]["high"]["surface"] = serde_json::json!({
            "type": "cylinder", "axis_point": [0.0, 0.0, 0.0], "axis_direction": [1.0, 0.0],
            "radius": 10.0, "branch": "positive",
        });
        let a = part("section_recess", r);
        let (w, problems) = planned(&a);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(w[0].terms.join(" "), "6 × 10 × 10 DEEP");
        assert_eq!(w[0].measurements[2].parameter, "pocket_max_depth.length");
        let located: Vec<_> = w[1..].iter().map(|w| (w.id.clone(), w.value)).collect();
        assert_eq!(
            located,
            [
                (
                    "d:f:section_recess:1/location_pocket.location.x".to_string(),
                    50.0
                ),
                (
                    "d:f:section_recess:1/location_pocket.location.y".to_string(),
                    50.0
                ),
            ]
        );
    }

    /// An edge-open polygonal recess is a pocket fixed by its edge: called out, not located.
    #[test]
    fn an_edge_open_pocket_is_not_located() {
        let chain = [
            ([-5.0, 3.0], 0.0),
            ([-5.0, -3.0], 0.0),
            ([5.0, -3.0], 0.0),
            ([5.0, 3.0], 0.0),
        ];
        let r = recess(
            "edge_open_recess",
            "polygonal",
            [[50.0, 97.0, 0.0], Z[1], Z[2], Z[3]],
            [4.0, 10.0],
            [false, true],
            false,
            &chain,
        );
        let a = part("section_recess", r);
        let (w, problems) = planned(&a);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(w.len(), 1, "{w:?}");
        assert_eq!(w[0].terms.join(" "), "6 × 10 × 6 DEEP");
        assert_eq!(w[0].views, ["plan"]);
    }

    /// A pocket whose long side starts on the part's box is located along it by that end, which
    /// measures nothing: an info problem, not a dimension; across it, by its centre.
    #[test]
    fn a_pocket_on_the_box_is_located_by_its_near_end() {
        let rect = [
            ([0.0, -3.0], 0.0),
            ([20.0, -3.0], 0.0),
            ([20.0, 3.0], 0.0),
            ([0.0, 3.0], 0.0),
        ];
        let r = recess(
            "pocket",
            "rectangular",
            [[0.0, 40.0, 4.0], Z[1], Z[2], Z[3]],
            [0.0, 6.0],
            [false, true],
            true,
            &rect,
        );
        let a = part("section_recess", r);
        let (w, problems) = planned(&a);
        assert_eq!(
            problems.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["p:location_on_datum:f:section_recess:1/x"]
        );
        assert_eq!(w.len(), 2, "{w:?}");
        assert_eq!(
            (w[1].id.as_str(), w[1].value),
            ("d:f:section_recess:1/location_pocket.location.y", 40.0)
        );
    }

    /// A hexagon 4 mm across flats along y, its centre at (30, 6), two flats square to z.
    fn hexagon(kind: &str, open: [bool; 2]) -> crate::model::Analysis {
        let r = 4. / 3f64.sqrt();
        let sides: Vec<([f64; 2], f64)> = (0..6)
            .map(|i| std::f64::consts::PI / 3. * i as f64)
            .map(|a| ([r * a.cos(), r * a.sin()], 0.))
            .collect();
        let frame = [[30., 0., 6.], [0., 1., 0.], [0., 0., 1.], [1., 0., 0.]];
        // v = x is the first of the section's coordinates here, so a corner points along z's
        // normal and the flats at z = 4 and z = 8 are level.
        let turned: Vec<_> = sides.iter().map(|([a, b], c)| ([*b, *a], *c)).collect();
        let mut a = part(
            "section_recess",
            recess(kind, "hexagonal", frame, [0., 5.], open, true, &turned),
        );
        a.level_supports = [4., 8.]
            .map(|z| crate::model::LevelSupport {
                faces: vec![0],
                z,
                x_span: [28., 32.],
                y_span: [0., 5.],
            })
            .into();
        a
    }

    fn texts(w: &[Want]) -> Vec<(String, String)> {
        w.iter()
            .map(|w| {
                let id = w.id.rsplit('/').next().unwrap();
                (id.to_string(), w.terms.join(" "))
            })
            .collect()
    }

    /// A hexagonal pocket is called out and located by its centre; one that goes through reads
    /// THRU and has no depth (#661).
    #[test]
    fn a_hexagon_is_called_out_and_located_by_its_centre() {
        let centre = [("location_pocket.x", "30"), ("location_pocket.z", "6")];
        for (kind, open, text) in [
            ("pocket", [true, false], "HEX 4 A/F × 5 DEEP"),
            ("passage", [true, true], "HEX 4 A/F THRU"),
        ] {
            let a = hexagon(kind, open);
            let (wants, problems) = planned(&a);
            assert!(problems.is_empty(), "{:?}", problems[0].message);
            let mut expected = vec![("polygon_across_flats.length", text)];
            expected.extend(centre);
            let got = texts(&wants);
            let got: Vec<_> = got.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
            assert_eq!(got, expected);
            let depth = |m: &Measurement| m.parameter == "pocket_depth.length";
            assert_eq!(wants[0].measurements.iter().any(depth), kind == "pocket");
        }
    }

    /// Two coaxial pieces of one through hexagon are one callout and one centre; the same
    /// hexagon elsewhere is a second.
    #[test]
    fn a_through_hexagon_cut_by_a_gap_is_one() {
        let mut a = hexagon("passage", [true, true]);
        let again = |a: &mut crate::model::Analysis, id: &str, at: [f64; 3]| {
            let mut f = a.features[0].clone();
            f.id = id.into();
            f.parameters["geometry"]["frame"]["origin"] = serde_json::json!(at);
            a.features.push(f);
        };
        again(&mut a, "f:section_recess:2", [30., 20., 6.]);
        let (wants, _) = planned(&a);
        assert_eq!(wants.len(), 3);
        assert_eq!(wants[0].terms.join(" "), "HEX 4 A/F THRU");
        assert!(wants.iter().all(|w| w.measurements.len() == 2));
        again(&mut a, "f:section_recess:3", [50., 0., 6.]);
        let (wants, _) = planned(&a);
        assert_eq!(wants[0].terms.join(" "), "2× HEX 4 A/F THRU");
        assert_eq!(wants.len(), 5);
    }

    fn drilled() -> crate::model::Analysis {
        let mut a = hexagon("pocket", [true, false]);
        let mut hole = part(
            "hole",
            serde_json::json!({ "diameter": 2.0, "location": [30.0, 0.0, 6.0],
                "axis": [0.0, -1.0, 0.0], "bottom": "through", "depth": 100.0,
                "cbore": null, "csink": null, "spotface": null }),
        );
        a.features.append(&mut hole.features);
        a
    }

    /// The rungs to z = 4 and z = 8 measured from *origin*, left beside *stated*.
    fn rungs_left(
        a: &crate::model::Analysis,
        stated: &[Want],
        origin: f64,
        default: bool,
        levels: &[f64],
    ) -> Vec<f64> {
        let mut kept: Vec<Kept> = stated
            .iter()
            .map(|w| (w.clone(), true, Some("front"), Vec::new()))
            .collect();
        kept.extend(levels.iter().map(|&z| {
            let parameter = format!("step_height.length.z{z}");
            let w = Want {
                id: format!("d:step_level/{parameter}"),
                measurements: vec![Measurement {
                    feature: "step_level".into(),
                    parameter,
                    value: (z - origin).abs(),
                }],
                shape: Shape::Linear {
                    a: [32., 0., origin],
                    b: [32., 0., z],
                    axis: 2,
                    a_edge: false,
                    b_edge: false,
                    order: 1,
                },
                ..planned(a).0[0].clone()
            };
            (w, default, Some("front"), Vec::new())
        }));
        let mut omitted = Vec::new();
        cover_hex_levels_of(
            a,
            &crate::model::Spec::default(),
            stated,
            &Default::default(),
            &mut kept,
            &mut omitted,
        );
        kept.iter()
            .filter(|(w, ..)| w.id.starts_with("d:step_level/"))
            .map(|(w, ..)| match w.shape {
                Shape::Linear { b, .. } => b[2],
                _ => unreachable!(),
            })
            .collect()
    }

    /// The rungs to a hexagon's own sides go only while its callout and both coordinates of its
    /// centre are kept, only if the author has not set the rung, and only if no other face lies
    /// at that height.
    #[test]
    fn rungs_to_a_hexagons_sides_yield_to_its_size_and_centre() {
        let a = hexagon("passage", [true, true]);
        let all = planned(&a).0;
        let without = |id: &str| -> Vec<Want> {
            all.iter()
                .filter(|w| !w.id.ends_with(id))
                .cloned()
                .collect()
        };
        let left = |stated: &[Want]| rungs_left(&a, stated, 0., true, &[4., 8.]);
        assert!(left(&all).is_empty());
        for id in [
            "polygon_across_flats.length",
            "location_pocket.x",
            "location_pocket.z",
        ] {
            assert_eq!(left(&without(id)), [4., 8.], "{id}");
        }
        assert_eq!(rungs_left(&a, &all, 0., false, &[4., 8.]), [4., 8.]);
        let mut shared = a.clone();
        shared.level_supports[0].faces.push(7);
        assert_eq!(rungs_left(&shared, &all, 0., true, &[4., 8.]), [4.]);
    }

    /// A kept dependency with no view cannot be drawn, so the heights to the hexagon's sides must
    /// stay (#661).
    #[test]
    fn rungs_stay_when_a_dependency_has_no_view() {
        let a = hexagon("passage", [true, true]);
        let all = planned(&a).0;
        for drop in 0..all.len() {
            let mut kept: Vec<Kept> = all
                .iter()
                .enumerate()
                .map(|(i, w)| (w.clone(), true, (i != drop).then_some("front"), Vec::new()))
                .collect();
            kept.extend([4., 8.].map(|z| {
                let parameter = format!("step_height.length.z{z}");
                let w = Want {
                    id: format!("d:step_level/{parameter}"),
                    measurements: vec![Measurement {
                        feature: "step_level".into(),
                        parameter,
                        value: z,
                    }],
                    shape: Shape::Linear {
                        a: [32., 0., 0.],
                        b: [32., 0., z],
                        axis: 2,
                        a_edge: false,
                        b_edge: false,
                        order: 1,
                    },
                    ..all[0].clone()
                };
                (w, true, Some("front"), Vec::new())
            }));
            let mut omitted = Vec::new();
            cover_hex_levels_of(
                &a,
                &crate::model::Spec::default(),
                &all,
                &Default::default(),
                &mut kept,
                &mut omitted,
            );
            let left: Vec<f64> = kept
                .iter()
                .filter(|(w, ..)| w.id.starts_with("d:step_level/"))
                .map(|(w, ..)| match w.shape {
                    Shape::Linear { b, .. } => b[2],
                    _ => unreachable!(),
                })
                .collect();
            assert_eq!(left, [4., 8.], "{}", all[drop].id);
        }
    }

    /// Measured from the part's top (z = 10) the same two rungs go, and a real step 4 below the
    /// top stays, though a side of the hexagon lies 4 above the bottom.
    #[test]
    fn a_step_as_far_from_the_top_as_a_hexagons_side_from_the_bottom_stays() {
        let mut a = hexagon("passage", [true, true]);
        a.level_supports.push(crate::model::LevelSupport {
            faces: vec![9],
            z: 6.,
            x_span: [0., 10.],
            y_span: [0., 100.],
        });
        let all = planned(&a).0;
        assert_eq!(rungs_left(&a, &all, 10., true, &[4., 6., 8.]), [6.]);
    }

    /// A hexagon round a hole takes the hole's location; without that on the drawing its centre
    /// is not stated and the rungs stay.
    #[test]
    fn a_hexagon_on_a_holes_axis_is_located_by_the_hole() {
        let a = drilled();
        let own = planned(&a).0;
        assert_eq!(texts(&own).len(), 1);
        assert_eq!(rungs_left(&a, &own, 0., true, &[4., 8.]), [4., 8.]);
        let at = |k: usize| {
            location(
                &[&a.features[1]],
                &format!("location.length.{}", AXES[k]),
                [30., 0., 6.],
                k,
                0.,
                "front",
                String::new(),
                crate::units::Units::Mm,
            )
        };
        let mut stated = own.clone();
        stated.push(at(0));
        assert_eq!(rungs_left(&a, &stated, 0., true, &[4., 8.]), [4., 8.]);
        stated.push(at(2));
        assert!(rungs_left(&a, &stated, 0., true, &[4., 8.]).is_empty());
    }

    /// The leader of a through hexagon ends on one of its walls; a blind one's may end on its
    /// floor's inscribed circle.
    #[test]
    fn a_through_hexagons_leader_ends_on_a_wall() {
        let sites = |a: &crate::model::Analysis| match &planned(a).0[0].shape {
            Shape::Callout { sites, .. } => sites.clone(),
            _ => unreachable!(),
        };
        assert_eq!(sites(&hexagon("pocket", [true, false])).len(), 1);
        let walls = sites(&hexagon("passage", [true, true]));
        assert_eq!(walls.len(), 6);
        for (p, r) in walls {
            assert_eq!(r, 0.);
            assert!(((p[0] - 30.).hypot(p[2] - 6.) - 2.).abs() < 1e-9, "{p:?}");
        }
    }
}
