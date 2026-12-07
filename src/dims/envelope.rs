//! The overall extents of a part that is not turned whole: its width, depth and height, each
//! stated once, outermost, in the first view that shows it. A part turned whole states its
//! diameter and length instead ([`super::turned`]), and whole-part polygonal stock its size across
//! flats and its length ([`super::stock`]).

use super::{AXES, Context, Measurement, P3, Planner, Problem, Shape, Want, want_id};

pub(super) const PLANNER: Planner = Planner { kinds: &[], wants };

/// The overall extents' names, by world axis.
pub(super) const NAMES: [&str; 3] = ["width", "depth", "height"];

/// The views that show world axis *axis*, preferred first.
pub(super) fn profile_views(axis: usize) -> Vec<&'static str> {
    match axis {
        0 => vec!["front", "plan"],
        1 => vec!["side", "plan"],
        _ => vec!["front", "side"],
    }
}

/// *other* with its coordinate *k* moved to *at*.
pub(super) fn corner(k: usize, at: f64, other: P3) -> P3 {
    let mut p = other;
    p[k] = at;
    p
}

fn wants(cx: &Context) -> (Vec<Want>, Vec<Problem>) {
    let fmt = |v| crate::dims::fmt_in(v, cx.spec.units);
    if cx.turned.is_some() || super::stock::whole(cx) || crate::springs::whole(cx.analysis) {
        return (Vec::new(), Vec::new());
    }
    let [lo, hi] = cx.analysis.envelope;
    let planned = planned(cx);
    let mut out = Vec::new();
    for (k, name) in NAMES.iter().enumerate() {
        if hi[k] - lo[k] <= 1e-6 {
            continue;
        }
        let v = value(planned, k, hi[k] - lo[k]);
        let views = profile_views(k);
        out.push(Want { units: cx.spec.units,
            id: want_id("envelope", &format!("{name}.length")),
            views: views.clone(),
            value: v,
            terms: vec![fmt(v)],
            measurements: vec![Measurement {
                feature: "envelope".into(),
                parameter: format!("{name}.length"),
                value: v,
            }],
            turning: None,
            basis: format!(
                "every overall extent is stated once, outermost: the {name} ({} extent) in the {} view",
                AXES[k], views[0]
            ),
            shape: Shape::Linear {
                a: corner(k, lo[k], lo),
                b: corner(k, hi[k], lo),
                axis: k,
                a_edge: true,
                b_edge: true,
                order: 2,
            },
        });
    }
    (out, Vec::new())
}

/// The overall extents quiddity's plan states, by axis ([`super::quiddity_plan::overall`]);
/// None when the Analysis has no planner input (its features are not Rust quiddity's, or it
/// predates the input) or quiddity refused to build one. A stale input never gets here: the
/// plan is refused first ([`super::quiddity_plan::stale`]).
fn planned(cx: &Context) -> Option<[Option<f64>; 3]> {
    let input = super::quiddity_plan::input(cx.analysis, cx.spec)?.ok()?;
    let (required, _) = quiddity::dimensioning::plan(&input);
    Some(super::quiddity_plan::overall(&input, &required))
}

/// The overall extent along axis *k*: the plan's, when it states one equal to the part's box
/// *boxed* but for rounding. Otherwise the box's, so that no drawing changes in this step of
/// #578. Both are questions for quiddity, not settled here:
/// - the plan states no overall extent where a bound of the box lies on no face it finds (a
///   bracket's rounded end, say: it conveys the extent as having no physical support);
/// - the plan's extent, measured between the faces on the bounds, is not the box's (NIST
///   STC-10's depth 31.0 against a box of 31.0000058, which prints 31.000).
fn value(planned: Option<[Option<f64>; 3]>, k: usize, boxed: f64) -> f64 {
    match planned.and_then(|p| p[k]) {
        Some(v) if (v - boxed).abs() <= 1e-9 * boxed.max(1.) => v,
        _ => boxed,
    }
}
