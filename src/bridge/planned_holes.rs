//! The sizes a hole states as quiddity's dimensioning planner states them (#578), read from the
//! Analysis's planner input alone, for the dimensions ([`crate::dims`]) and for lint
//! ([`crate::lint`]) to state and check the same sizes.
//!
//! Each size draftwright measures ([`own_sizes`]) is the plan's where the plan states it as
//! draftwright measures it, and by the decided rules otherwise ([`adopt`]); every other
//! difference keeps draftwright's value, a question for quiddity.

use std::collections::{BTreeMap, BTreeSet};

use super::holes::{Hole, MouthChamfer, Recess};
use crate::dims::quiddity_plan::HoleSizes;
use crate::model::Analysis;

/// What a hole's callout states as quiddity's plan states it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stated {
    /// Its sizes by the planner's role (`bore.depth`, `counterbore.depth`,
    /// `mouth_chamfer.size`, …): the plan's value, or None where the plan leaves it off. A role
    /// not listed keeps draftwright's own value.
    pub sizes: BTreeMap<String, Option<f64>>,
    /// Far steps only the plan finds, outermost first, each depth from the far surface.
    pub far_steps: Vec<Recess>,
    /// Whether the planner drills the hole the other way from the recognition's record
    /// ([`chamfer_role`]).
    pub flipped: bool,
}

/// The planner's role of mouth chamfer *c*: the opening's (`mouth_chamfer`), or a through
/// hole's far end's (`far_mouth_chamfer`), as the planner drills the hole (*flipped*: the other
/// way from the recognition's record, whose opening *c*'s `at_opening` is judged from).
pub fn chamfer_role(c: &MouthChamfer, flipped: bool) -> &'static str {
    if c.at_opening != flipped {
        "mouth_chamfer"
    } else {
        "far_mouth_chamfer"
    }
}

/// *h*'s sizes as draftwright measures them, by the planner's role; *flipped* as in
/// [`chamfer_role`]. A chamfer cut alike at both ends (`BOTH SIDES`) is a size at each.
pub fn own_sizes(h: &Hole, flipped: bool) -> Vec<(String, f64)> {
    let mut out = vec![("bore.diameter".to_string(), h.diameter)];
    if let Some(depth) = h.depth_from_mouth() {
        out.push(("bore.depth".into(), depth));
    }
    let far = h
        .far_steps
        .iter()
        .enumerate()
        .map(|(i, r)| (format!("far_steps.{i}"), *r));
    for (role, r) in h.steps_from_face().into_iter().chain(far) {
        out.push((format!("{role}.diameter"), r.diameter));
        if let Some(depth) = r.from_mouth() {
            out.push((format!("{role}.depth"), depth));
        }
    }
    if let Some(c) = h.countersink {
        out.push(("countersink.diameter".into(), c.diameter));
        out.extend(c.angle.map(|a| ("countersink.angle".to_string(), a)));
    }
    let (near, far, both) = h.chamfers();
    let other = |c: MouthChamfer| MouthChamfer {
        at_opening: !c.at_opening,
        ..c
    };
    let far = far.or(near.filter(|_| both).map(other));
    for c in near.into_iter().chain(far) {
        let role = chamfer_role(&c, flipped);
        out.push((format!("{role}.size"), c.size));
        out.push((format!("{role}.angle"), c.angle));
    }
    out
}

/// What *h* states of *planned*, its sizes in quiddity's plan:
///
/// - a size the plan states as draftwright measures it (to 1e-9 relative: float noise) is the
///   plan's;
/// - a blind hole whose bottom is unknown states no depth: the plan leaves it off (decided for
///   #578), and the dimensions report it;
/// - a mouth chamfer's size and angle are the plan's (quiddity#464; decided for #578);
/// - a step's depth measured from a sloping entry face is the plan's, from where the hole's
///   axis meets that face (decided for #578: NIST CTC-02's counterbore and far steps);
/// - far steps the plan finds and draftwright does not are stated, unless each is a near step
///   cut alike at the far mouth, which the callout already states (`BOTH SIDES`: NIST FTC-10);
/// - every other difference keeps draftwright's value: each is a question for quiddity. A
///   threaded blind hole's depth is one: it is the bore's own length plus its mouth chamfer
///   (decided, #568), so where the plan's threaded drilling depth differs, draftwright's is kept.
pub fn adopt(h: &Hole, planned: &HoleSizes) -> Stated {
    let dot: f64 = (0..3).map(|k| planned.direction[k] * h.direction[k]).sum();
    let mut out = Stated {
        flipped: dot < 0.0,
        ..Stated::default()
    };
    for (role, v) in own_sizes(h, out.flipped) {
        let chamfer = role.starts_with("mouth_chamfer.") || role.starts_with("far_mouth_chamfer.");
        let tilted =
            role.ends_with(".depth") && role != "bore.depth" && planned.tilted.contains(&role);
        match planned.sizes.get(&role) {
            Some(&q) if (q - v).abs() <= 1e-9 * v.abs().max(1.) || chamfer || tilted => {
                out.sizes.insert(role, Some(q));
            }
            None if role == "bore.depth" && planned.unknown_bottom => {
                out.sizes.insert(role, None);
            }
            // A question for quiddity: the plan states another value, or none.
            _ => {}
        }
    }
    if h.through && h.far_steps.is_empty() {
        let size = |i: usize, q: &str| planned.sizes.get(&format!("far_steps.{i}.{q}")).copied();
        let near = h.steps_from_face();
        let mut i = 0;
        while let (Some(diameter), Some(depth)) = (size(i, "diameter"), size(i, "depth")) {
            out.far_steps.push(Recess {
                diameter,
                depth: Some(depth),
                entry: 0.0,
            });
            i += 1;
        }
        let same = |a: f64, b: f64| (a - b).abs() <= 1e-6 * a.abs().max(1.);
        let alike = out.far_steps.iter().all(|f| {
            near.iter().any(|(_, r)| {
                same(r.diameter, f.diameter)
                    && r.from_mouth()
                        .is_some_and(|d| same(d, f.depth.unwrap_or(f64::NAN)))
            })
        });
        if alike {
            out.far_steps.clear();
        }
    }
    out
}

/// What each of *holes*, the Analysis's holes read with their threads, states of quiddity's
/// plan, by feature ID, under *process* (the drawn Spec's, else the Analysis's own); empty when
/// the Analysis has no planner input or quiddity refused to build one.
pub fn stated(
    analysis: &Analysis,
    holes: &[&Hole],
    process: Option<crate::process::Process>,
) -> BTreeMap<String, Stated> {
    let threaded: BTreeSet<&str> = holes
        .iter()
        .filter(|h| h.threaded)
        .map(|h| h.feature.id.as_str())
        .collect();
    let Some(planned) = crate::dims::quiddity_plan::hole_sizes(analysis, process, &threaded) else {
        return BTreeMap::new();
    };
    holes
        .iter()
        .filter_map(|h| {
            let p = planned.get(&h.feature.id)?;
            Some((h.feature.id.clone(), adopt(h, p)))
        })
        .collect()
}
