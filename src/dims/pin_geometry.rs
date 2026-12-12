//! Coordinate constraints reconstructed through the ordinary geometry constructors.
use super::*;
use crate::placement_intent::{Place, Side};

pub(crate) struct Recipes {
    wants: Vec<Want>,
}
impl Recipes {
    pub(crate) fn new(a: &Analysis, spec: &Spec, views: &[PlannedView]) -> Self {
        let (mut wants, ..) = pmi_policy::wants(a, spec);
        callouts::apply(a, spec, &mut wants);
        let _ = schemes::apply(a, spec, &mut wants);
        let _ = authored::append(a, spec, &mut wants);
        let _ = profile_angles::apply(a, spec, &mut wants);
        detail_routes(a, &mut wants, views);
        Self { wants }
    }
    /// A recipe is emitted only after every regenerated ink field matches exactly.
    pub(crate) fn encode(
        &self,
        a: &Analysis,
        spec: &Spec,
        view: &PlannedView,
        d: &PlannedDimension,
    ) -> Option<(Place, Option<usize>, usize)> {
        let target = d.placed.as_ref()?;
        let frames = std::iter::once(None).chain(
            view.line_pose
                .iter()
                .flat_map(|(_, shifts)| (0..=shifts.len()).map(Some)),
        );
        for initial in frames {
            let mut place = Place {
                view: Some(d.view.clone()),
                pinned: true,
                ..Default::default()
            };
            if d.kind == "linear" {
                for side in [Side::Above, Side::Below, Side::Left, Side::Right] {
                    place.side = Some(side);
                    for lane in 0..96 {
                        place.lane = Some(lane);
                        place.offset = None;
                        let first = self
                            .construct(a, spec, view, d, &place, (initial, None))
                            .into_iter()
                            .next();
                        let Some(base) = first else {
                            continue;
                        };
                        if base.rotation != target.rotation
                            || base.arrows.first().zip(target.arrows.first()).is_none_or(
                                |(x, y)| {
                                    (x[0][usize::from(base.rotation == 0.)]
                                        - y[0][usize::from(base.rotation == 0.)])
                                    .abs()
                                        > 1e-7
                                },
                            )
                        {
                            continue;
                        }
                        if let Some(variant) = self
                            .candidates(a, spec, view, d, &place, initial)
                            .iter()
                            .position(|p| p == target)
                        {
                            return Some((place, initial, variant));
                        }
                        let delta = [0, 1].map(|k| rounded(target.label_at[k] - base.label_at[k]));
                        place.offset = (delta != [0., 0.]).then_some(delta);
                        let candidates = self.candidates(a, spec, view, d, &place, initial);
                        if let Some(variant) = candidates.iter().position(|p| p == target) {
                            return Some((place, initial, variant));
                        }
                    }
                }
            } else if d.kind == "angular" {
                for lane in 0..128 {
                    place.lane = Some(lane);
                    if let Some(variant) = self
                        .candidates(a, spec, view, d, &place, initial)
                        .iter()
                        .position(|p| p == target)
                    {
                        return Some((place, initial, variant));
                    }
                }
            } else if d.kind == "callout" {
                let mut elbow = target.lines.first()?[1];
                let (recipe_view, shifts) = recipe_frame(view, initial)?;
                for delta in shifts.iter().rev() {
                    for k in 0..2 {
                        elbow[k] -= delta[k];
                    }
                }
                let at = recipe_view.at;
                place.offset = Some([0, 1].map(|k| rounded(elbow[k] - at[k])));
                if let Some(variant) = self
                    .candidates(a, spec, view, d, &place, initial)
                    .iter()
                    .position(|p| p == target)
                {
                    return Some((place, initial, variant));
                }
            }
        }
        None
    }
    pub(crate) fn candidates(
        &self,
        a: &Analysis,
        spec: &Spec,
        view: &PlannedView,
        d: &PlannedDimension,
        place: &Place,
        initial: Option<usize>,
    ) -> Vec<Placed> {
        let mut out = self.construct(a, spec, view, d, place, (initial, None));
        if d.kind == "linear" {
            let count = recipe_frame(view, initial).map_or(0, |(_, shifts)| shifts.len());
            for stage in 0..=count {
                for p in self.construct(a, spec, view, d, place, (initial, Some(stage))) {
                    if !out.contains(&p) {
                        out.push(p);
                    }
                }
            }
        }
        out
    }
    fn construct(
        &self,
        a: &Analysis,
        spec: &Spec,
        view: &PlannedView,
        d: &PlannedDimension,
        place: &Place,
        selection: (Option<usize>, Option<usize>),
    ) -> Vec<Placed> {
        let (initial, label_stage) = selection;
        let Some(w) = self.wants.iter().find(|w| w.id == d.id) else {
            return Vec::new();
        };
        let mut w = w.clone();
        w.terms.clone_from(&d.terms);
        if let Some(name) = view.id.strip_prefix("v:") {
            route_sites(a, &mut w, name);
        }
        let Some((view, shifts)) = recipe_frame(view, initial) else {
            return Vec::new();
        };
        let f = Frame::new(a, &view);
        let mut candidates = if d.kind == "linear" {
            let Some(side) = place.side else {
                return Vec::new();
            };
            let side = match side {
                Side::Above => placement::Side::Above,
                Side::Below => placement::Side::Below,
                Side::Left => placement::Side::Left,
                Side::Right => placement::Side::Right,
            };
            let lane = place.lane.unwrap_or(0);
            let candidate = match lane {
                0..32 => placement::place(&f, &w, side, lane),
                32..64 => placement::interior_lanes(&f, &w, side, false)
                    .into_iter()
                    .nth(lane - 32),
                _ => placement::opening_lanes(&f, &w, side)
                    .into_iter()
                    .nth(lane - 64),
            };
            let Some(mut p) = candidate else {
                return Vec::new();
            };
            if let Some(delta) = place.offset {
                p.label_at = [p.label_at[0] + delta[0], p.label_at[1] + delta[1]];
                crate::placement_intent::move_box(&mut p.label_box, delta);
            }
            let mut adjusted = d.clone();
            adjusted.placed = Some(p.clone());
            placement::nearest_shared_witnesses(
                a,
                spec,
                std::slice::from_ref(&view),
                std::slice::from_mut(&mut adjusted),
            );
            let mut result = vec![p];
            if let Some(p) = adjusted.placed
                && !result.contains(&p)
            {
                result.push(p);
            }
            result
        } else if d.kind == "angular" {
            let Shape::Angular { angle, alternates } = &w.shape else {
                return Vec::new();
            };
            angular::pin_candidates(&f, angle, alternates, &w.terms, place.lane.unwrap_or(0))
        } else if d.kind == "callout" {
            let Some(hint) = place.offset else {
                return Vec::new();
            };
            // Only the bounded producer coordinates are persisted; all ink is fresh.
            let drawable = [
                crate::layout::margin(),
                crate::layout::margin(),
                100000.,
                100000.,
            ];
            leaders::pin_candidates(&f, &w, drawable, hint, view.at)
        } else {
            return Vec::new();
        };
        for stage in 0..=shifts.len() {
            if label_stage == Some(stage) && d.kind == "linear" {
                native_labels(&mut candidates);
            }
            if let Some(delta) = shifts.get(stage) {
                for p in &mut candidates {
                    for q in p.lines.iter_mut().chain(&mut p.arrows).flatten() {
                        crate::placement_intent::move_point(q, *delta);
                    }
                    crate::placement_intent::move_point(&mut p.label_at, *delta);
                    crate::placement_intent::move_box(&mut p.label_box, *delta);
                }
            }
        }
        candidates
    }
}

fn rounded(n: f64) -> f64 {
    (n * 10000.).round() / 10000.
}

fn recipe_frame(view: &PlannedView, initial: Option<usize>) -> Option<(PlannedView, Vec<P2>)> {
    let mut v = view.clone();
    let Some(stage) = initial else {
        return Some((v, Vec::new()));
    };
    let (at, shifts) = view.line_pose.as_ref()?;
    if stage > shifts.len() {
        return None;
    }
    v.at = *at;
    for delta in &shifts[..stage] {
        crate::placement_intent::move_point(&mut v.at, *delta);
    }
    Some((v, shifts[stage..].to_vec()))
}

fn native_labels(out: &mut Vec<Placed>) {
    for base in out.clone() {
        let variants = std::iter::once(label_lanes::outward_heads(&base))
            .chain(label_lanes::centered_short(&base))
            .chain(label_lanes::alternatives_placed(
                &base,
                [-100000., -100000., 100000., 100000.],
                &[],
            ))
            .chain(placement::slides(&base, [-100000., -100000., 100000., 100000.]).take(128));
        for p in variants {
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
}

/// The origin each of *dims*' linear locations is drawn from (#611): its axis, its station and
/// how a basis names it. A location runs from its origin, its want's *a*, to its feature, *b*,
/// in the wants regenerated under the loaded engine pins. A station a re-plan would hold for
/// it (*held*) comes first when it gives the drawn value; then the want's, when its value is the drawn
/// one; else (an incremental plan kept the dimension's earlier basis) the station the drawn
/// value measures from, the named one within the part.
///
/// Also each *covered* location's, merged into a dimension that carries its measurement (#616):
/// drawn with the value that measurement holds, so a re-plan that keeps its origin keeps the
/// merged measurement as drawn.
pub(crate) fn drawn_origins(
    a: &Analysis,
    spec: &Spec,
    views: &[PlannedView],
    dims: &[PlannedDimension],
    covered: &[String],
    held: &dyn Fn(&str, usize) -> Vec<f64>,
) -> BTreeMap<String, crate::engine_pins::Basis> {
    let recipes = Recipes::new(a, spec, views);
    // A covered location's drawn value: the measurement a dimension carries for it.
    let merged = |w: &Want| {
        let first = w.measurements.first()?;
        dims.iter()
            .filter(|d| d.id != w.id)
            .flat_map(|d| &d.measurements)
            .find(|m| m.feature == first.feature && m.parameter == first.parameter)
            .map(|m| m.value)
    };
    let drawn = dims
        .iter()
        .map(|d| (d.id.as_str(), Some(d.value)))
        .chain(covered.iter().map(|id| (id.as_str(), None)));
    let mut out = BTreeMap::new();
    for (id, value) in drawn {
        let Some(w) = recipes.wants.iter().find(|w| w.id == id) else {
            continue;
        };
        let Shape::Linear {
            a: p,
            b: q,
            axis: k,
            ..
        } = &w.shape
        else {
            continue;
        };
        let k = *k;
        if !w
            .measurements
            .first()
            .is_some_and(|m| pmi_policy::planned_location_role(&m.parameter))
        {
            continue;
        }
        let Some(value) = value.or_else(|| merged(w)) else {
            continue;
        };
        let fits = |c: f64| ((q[k] - c).abs() - value).abs() < 1e-6;
        // A held station may lie on the far side of the feature from the want's origin (NIST
        // CTC-01's step level f2, midway between its bottom and datum A): a re-plan holds it
        // there, so it is the one drawn. Requiring the want's side records the other, and the
        // reload then drops the boss height that level shares (`compact_native_…_reload`).
        let station = if let Some(c) = held(id, k).into_iter().find(|&c| fits(c)) {
            c
        } else if (w.value - value).abs() < 1e-6 {
            p[k]
        } else {
            // The station the drawn value measures from: within the part, a named origin (a
            // box side, a datum, a planned face) before another feature's plane, the want's
            // side of the feature first.
            let mut candidates = [q[k] - value, q[k] + value];
            if p[k] > q[k] {
                candidates.reverse();
            }
            let [lo, hi] = a.envelope;
            let inside = |c: f64| c > lo[k] - 1e-6 && c < hi[k] + 1e-6;
            let named = |c: f64| !holes::origin_name(a, spec, k, c).starts_with("the plane at");
            candidates
                .into_iter()
                .find(|&c| inside(c) && named(c))
                .or_else(|| candidates.into_iter().find(|&c| inside(c)))
                .unwrap_or(candidates[0])
        };
        out.insert(
            id.to_string(),
            crate::engine_pins::Basis {
                axis: k,
                station,
                from: Some(holes::origin_name(a, spec, k, station)),
            },
        );
    }
    out
}

/// Pins written before a covered location's drawn origin was recorded (#616): a location
/// merged into a pinned dimension states the value the planner gives it, as it did when pinned,
/// not one from the pins' origin frame, which can be another origin (NIST CTC-02's seat f473 in
/// y, 326 under its dimension's 526). A hole table's rows, measured from that frame, are left
/// as they are.
pub(crate) fn merged_as_planned(
    a: &Analysis,
    pins: &crate::engine_pins::EnginePins,
    plan: &mut crate::model::Plan,
) {
    // A file from before #616: no pin without ink records an origin. A newer file records one
    // for every covered or unplaced location it can, so its pins without one are not locations.
    if pins
        .annotations
        .values()
        .any(|p| p.omit && p.basis.is_some())
    {
        return;
    }
    let old = |id: &str| pins.annotations.get(id).is_some_and(|p| p.omit);
    // The covered items, in those pins, of each dimension that covers one.
    let mut covered: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for o in &plan.omitted {
        if let crate::items::State::Covered { by } = &o.state
            && old(&o.id)
        {
            covered.entry(by.clone()).or_default().push(o.id.clone());
        }
    }
    let merged = |d: &PlannedDimension| {
        pins.annotations.get(&d.id).is_some_and(|p| !p.omit)
            && (d
                .measurements
                .iter()
                .skip(1)
                .any(|m| pmi_policy::planned_location_role(&m.parameter))
                || covered.contains_key(&d.id))
    };
    if !plan.dimensions.iter().any(merged) || !pins.annotations.keys().any(|id| old(id)) {
        return;
    }
    let spec = plan.resolved_spec().into_owned();
    let planned = {
        let _unpinned = crate::engine_pins::suspend();
        pmi_policy::wants(a, &spec).0
    };
    let merges: Vec<(usize, Vec<Measurement>)> = plan
        .dimensions
        .iter()
        .enumerate()
        .filter(|(_, d)| merged(d))
        .map(|(i, d)| {
            // A covered location re-planned from the frame states another value, so it was not
            // given to its dimension (#623). Give it the planner's, when that is the label's.
            let ids = covered.get(&d.id).map_or(&[][..], Vec::as_slice);
            let gained = planned
                .iter()
                .filter(|w| ids.contains(&w.id))
                .flat_map(|w| &w.measurements)
                .filter(|m| {
                    pmi_policy::planned_location_role(&m.parameter)
                        && (m.value - d.value).abs() <= crate::lint::redundancy::TOL
                        && !d
                            .measurements
                            .iter()
                            .any(|n| n.feature == m.feature && n.parameter == m.parameter)
                })
                .cloned()
                .collect();
            (i, gained)
        })
        .collect();
    for (i, gained) in merges {
        let d = &mut plan.dimensions[i];
        d.measurements.extend(gained);
        let own = d.id.clone();
        for m in d.measurements.iter_mut().skip(1) {
            if !pmi_policy::planned_location_role(&m.parameter) {
                continue;
            }
            // The covered location that states it (one shared ordinate may state several).
            if let Some(value) = planned
                .iter()
                .filter(|w| w.id != own && old(&w.id))
                .flat_map(|w| &w.measurements)
                .find(|f| f.feature == m.feature && f.parameter == m.parameter)
                .map(|f| f.value)
            {
                m.value = value;
            }
        }
    }
}
