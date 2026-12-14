//! The adapter to quiddity's dimensioning planner (`quiddity::dimensioning`, #578): the
//! planner's input for a part, built once when the part is recognised and stored in the
//! Analysis; at plan time its draft-angle limit set by the part's process and its datums by the
//! Analysis's PMI; and draftwright's feature IDs for the features the planner names.
//!
//! The stored input is a second record of the recognition the Analysis's features come from,
//! so it is keyed by that recognition (quiddity's fingerprints of it) and by the
//! quiddity that built it: an input of another key is refused ([`stale`]), never planned.

use crate::model::{Analysis, PlannerInput, Spec};
use crate::pmi::{Category, Reading};
use crate::process::{self, Process};
use haecceity::Part;
use quiddity::dimensioning::{Datum, Input, Kind, Origin, PatternRole, Policy, Required};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const AXES: [&str; 3] = ["x", "y", "z"];

/// The largest inclination, in degrees, at which the planner treats a face as drafted rather
/// than as a face of its own to locate: 5° for moulded and cast parts, whose faces carry draft;
/// none for the rest, whose faces are as modelled (machined, printed, sheet metal, and parts
/// whose process is not stated, which resolve to machined).
pub(crate) fn draft_angle_max_deg(process: Process) -> f64 {
    match process {
        Process::Moulded | Process::Cast => 5.,
        Process::Machined
        | Process::Fdm
        | Process::Resin
        | Process::Powder
        | Process::Metal
        | Process::SheetMetal => 0.,
    }
}

/// The datums the file's semantic PMI places on faces, for the planner's origins.
fn datums(a: &Analysis) -> Vec<Datum> {
    let Some(Reading::Read(report)) = &a.pmi else {
        return Vec::new();
    };
    report
        .records
        .iter()
        .filter(|r| r.category == Category::Datum && !r.faces.is_empty())
        .map(|r| Datum::new(r.label.clone(), r.faces.clone()))
        .collect()
}

/// The planner's policy for *a* under *spec*'s process (the Spec's, else the file's, else the
/// material's).
fn policy(a: &Analysis, spec: &Spec) -> Policy {
    let mut policy = Policy::default();
    policy.draft_angle_max_deg =
        draft_angle_max_deg(process::resolve(a.bom.as_ref(), spec).process);
    policy
}

/// The key of the recognition an input is built from: a SHA-256 of quiddity's *fingerprints*
/// of it. Spec corrections change the Analysis's features, not its fingerprints, so a corrected
/// Analysis keeps its input.
fn recognition_key(fingerprints: &quiddity::Fingerprints) -> String {
    // Invariant: fingerprints are plain data; serialising them performs no I/O and cannot fail.
    Sha256::digest(serde_json::to_vec(fingerprints).unwrap())
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

/// The planner's input for *part*, analysed as *a*, from *recognition*, the recognition of
/// *part* that gives *a*'s features: quiddity's recognition is not repeated (quiddity#462).
pub(crate) fn build(
    part: &Part,
    a: &Analysis,
    recognition: &quiddity::correspondence::Recognition,
) -> PlannerInput {
    let built =
        Input::from_recognition_with(part, recognition, datums(a), policy(a, &Spec::default()));
    PlannerInput {
        producer: quiddity::correspondence::PRODUCER.into(),
        recognition: recognition_key(&recognition.fingerprints),
        refused: built.as_ref().err().cloned(),
        input: built.ok(),
        holes: a
            .features
            .iter()
            .filter(|f| f.kind == "hole")
            .map(|f| (f.id.clone(), feature_key(f)))
            .collect(),
    }
}

/// The key of a feature as it stands: a SHA-256 of its JSON.
fn feature_key(f: &crate::bridge::Feature) -> String {
    // Invariant: features are plain data; serialising them performs no I/O and cannot fail.
    Sha256::digest(serde_json::to_vec(f).unwrap())
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

/// Why *a*'s stored planner input may not be planned, if it may not: another quiddity built
/// it, or it was built from another recognition than the one *a*'s fingerprints record.
pub(crate) fn stale(a: &Analysis) -> Option<String> {
    let stored = a.planner_input.as_ref()?;
    if stored.producer != quiddity::correspondence::PRODUCER {
        return Some(format!(
            "The Analysis's dimensioning planner input was built by {}, not this draftwright's {}; analyse the STEP file again.",
            stored.producer,
            quiddity::correspondence::PRODUCER
        ));
    }
    let current = a.fingerprints.as_ref().map(recognition_key);
    (current.as_deref() != Some(stored.recognition.as_str())).then(|| {
        "The Analysis's dimensioning planner input was built from another recognition than its fingerprints record; analyse the STEP file again.".to_string()
    })
}

/// The planner's input for *a* under *spec*: the stored input, with the draft limit of the
/// part's process and the datums of *a*'s PMI. None when *a* has no stored input; an error
/// when it is stale ([`stale`]) or quiddity refused to build it.
pub(crate) fn input(a: &Analysis, spec: &Spec) -> Option<Result<Input, String>> {
    let stored = a.planner_input.as_ref()?;
    if let Some(why) = stale(a) {
        return Some(Err(why));
    }
    let Some(input) = &stored.input else {
        return Some(Err(stored.refused.clone().unwrap_or_default()));
    };
    let mut input = input.clone();
    input.policy.draft_angle_max_deg = policy(a, spec).draft_angle_max_deg;
    #[cfg(test)]
    tests::SEEN.with(|s| s.borrow_mut().push(input.policy.draft_angle_max_deg));
    // Datums are passed through unchanged when they carry no stated plane (as [`datums`]'
    // never do), so the Analysis's current PMI (an authored PMI model's, say) replaces them.
    input.datums = datums(a);
    spec_origins(a, spec, &mut input);
    Some(Ok(input))
}

/// The planner's axis and sense for the part's axis *w*: the axis of the input's frame along
/// it, and whether it runs the other way. None when no axis of the planner's frame is the part's.
fn planning_axis(input: &Input, w: usize) -> Option<(usize, bool)> {
    let rows = [input.frame.x, input.frame.y, input.frame.z];
    (0..3)
        .find(|&j| (rows[j][w].abs() - 1.).abs() < 1e-9)
        .map(|j| (j, rows[j][w] < 0.))
}

/// The Spec's stated origins (`origin/<axis>`) as the planner's: `min` and `max` as its
/// `Origin::Minimum` and `Origin::Maximum`, any other reference (a face, an axis) as a datum
/// given by its plane, `origin-<axis>`, named by `Origin::Datum`. A reference the Analysis
/// cannot resolve leaves the planner's own origin; the drawing's origin pass reports it.
fn spec_origins(a: &Analysis, spec: &Spec, input: &mut Input) {
    for (w, axis) in AXES.iter().enumerate() {
        let Some(reference) = spec.origin.get(*axis) else {
            continue;
        };
        let Some((j, reversed)) = planning_axis(input, w) else {
            continue;
        };
        input.policy.origins[j] = match (reference.as_str(), reversed) {
            ("min", false) | ("max", true) => Origin::Minimum,
            ("max", false) | ("min", true) => Origin::Maximum,
            _ => {
                let Some(v) = super::pmi_policy::origin(a, reference, w) else {
                    continue;
                };
                let mut at = a.envelope[0];
                at[w] = v;
                let label = format!("origin-{axis}");
                let faces = reference
                    .strip_prefix("face:")
                    .and_then(|f| f.parse().ok())
                    .into_iter()
                    .collect();
                input.datums.push(Datum::with_plane(
                    label.clone(),
                    faces,
                    input.frame.to_local(at),
                    quiddity::dimensioning::axis_direction(j),
                ));
                Origin::Datum(label)
            }
        };
    }
}

/// Where quiddity's plan measures a part's locations from along one of the part's axes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PlannedOrigin {
    /// Its station along the part's axis.
    pub at: f64,
    /// It is a plane (a curved end's tangent is not).
    pub plane: bool,
    /// It is a datum's: the file's (its faces) or the Spec's stated origin (`origin/<axis>`).
    pub datum: bool,
}

/// What quiddity's plan states of the locations of holes and hole patterns.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct HoleLocations {
    /// By draftwright's feature ID (a hole's, or a pattern's) and the part's axis: the origin
    /// the plan locates it from, by a location of its own or by another that conveys it; or
    /// the reason the plan gives where it states no location (`zero length: …`, `on the axis:
    /// …`, `no physical support: …`). A feature and axis not listed the plan does not mention.
    pub located: BTreeMap<(String, usize), Result<PlannedOrigin, String>>,
    /// The origin the plan's hole and pattern locations measure from, by the part's axis.
    pub origins: [Option<PlannedOrigin>; 3],
    /// The origin the plan's levels measure from, by the part's axis (quiddity's step heights,
    /// shoulders and other principal planes, all from that axis's origin, as its holes are).
    pub level_origins: [Option<PlannedOrigin>; 3],
    /// The levels the plan locates from [`HoleLocations::level_origins`].
    pub levels: Vec<PlannedLevel>,
}

impl HoleLocations {
    /// The plan's origin along the part's axis *k*: its holes', else its levels' (one origin per
    /// axis: quiddity measures both from its origin of that axis).
    pub(crate) fn axis_origin(&self, k: usize) -> Option<&PlannedOrigin> {
        self.origins[k].as_ref().or(self.level_origins[k].as_ref())
    }
}

/// A level quiddity's plan locates from its origin along one of the part's axes: a step height,
/// a shoulder or another principal plane.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PlannedLevel {
    /// The part's axis.
    pub axis: usize,
    /// The level's station along it (for a repeat, the first level from the origin).
    pub at: f64,
    /// The planned distance from the origin (for a repeat, the mean rise).
    pub nominal: f64,
    /// The rises a repeat states (`N×`); 1 for a single level.
    pub count: usize,
}

/// What quiddity's plan states of the locations of *a*'s holes and hole patterns under *spec*
/// (its process and stated origins). None when *a* has no planner input or quiddity refused to
/// build one: the locations keep draftwright's own origins.
pub(crate) fn hole_locations(a: &Analysis, spec: &Spec) -> Option<HoleLocations> {
    // Invariant: the key's parts are plain data; serialising them performs no I/O.
    let key = serde_json::to_vec(&(spec.process, &spec.origin)).unwrap();
    crate::planning::memo(a, "quiddity-hole-locations", key, || {
        hole_locations_uncached(a, spec)
    })
}

/// A plan of *a* by quiddity's planner under *spec* (its process and stated origins), with its
/// input; None as [`input`] gives none or an error. Planned once per planning session.
pub(crate) type Planned =
    std::rc::Rc<(Input, Vec<Required>, Vec<quiddity::dimensioning::Conveyed>)>;

pub(crate) fn planned(a: &Analysis, spec: &Spec) -> Option<Planned> {
    // Invariant: the key's parts are plain data; serialising them performs no I/O.
    let key = serde_json::to_vec(&(spec.process, &spec.origin)).unwrap();
    crate::planning::memo(a, "quiddity-plan", key, || {
        let input = input(a, spec)?.ok()?;
        let (required, conveyed) = quiddity::dimensioning::plan(&input);
        Some(std::rc::Rc::new((input, required, conveyed)))
    })
}

fn hole_locations_uncached(a: &Analysis, spec: &Spec) -> Option<HoleLocations> {
    let planned = planned(a, spec)?;
    let (input, required, conveyed) = &*planned;
    let ids = FeatureIds::new(a);
    // The planner's hole IDs as draftwright's.
    let holes: BTreeMap<&str, &str> = input
        .holes
        .iter()
        .filter_map(|h| Some((h.support.feature.as_str(), ids.of(&h.support)?)))
        .collect();
    // The planner's pattern IDs, and its line patterns' members, as draftwright's patterns.
    let ours = a
        .recognition
        .as_ref()
        .map_or(&[][..], |r| r.patterns.as_slice());
    let mut patterns: BTreeMap<String, &str> = BTreeMap::new();
    let mut members: BTreeMap<&str, &str> = BTreeMap::new();
    for p in &input.patterns {
        let mut p = p.clone();
        p.members.sort();
        let mut mapped: Vec<&str> = p
            .members
            .iter()
            .filter_map(|m| holes.get(m.as_str()).copied())
            .collect();
        mapped.sort_unstable();
        let Some(dw) = ours.iter().find(|q| {
            let mut m: Vec<&str> = q.members.iter().map(String::as_str).collect();
            m.sort_unstable();
            m == mapped
        }) else {
            continue;
        };
        members.extend(mapped.iter().map(|&h| (h, dw.id.as_str())));
        patterns.insert(p.id(), dw.id.as_str());
    }
    // Every draftwright pattern a hole belongs to: a pattern is located by a location to any of
    // its members, or one the plan conveys to them (a shared station), from the same origin.
    let pattern_of: BTreeMap<&str, &str> = ours
        .iter()
        .flat_map(|q| q.members.iter().map(move |m| (m.as_str(), q.id.as_str())))
        .collect();
    // The part's axis a principal location of the planner's measures along.
    let part_axis =
        |j: usize| (0..3).find(|&w| planning_axis(input, w).is_some_and(|(k, _)| k == j));
    // The owner (draftwright's ID) a location to the planner's *to* with *role* locates.
    let owner = |to: &str, role: Option<&PatternRole>| -> Option<&str> {
        if let Some(p) = patterns.get(to) {
            return Some(p);
        }
        // A pattern of the planner's whose members are not one of draftwright's patterns, named
        // `hole:<a>.<b>…`: by its first member draftwright knows.
        let hole = holes.get(to).copied().or_else(|| {
            let (kind, ns) = to.split_once(':')?;
            ns.split('.')
                .find_map(|n| holes.get(format!("{kind}:{n}").as_str()).copied())
        })?;
        if role == Some(&PatternRole::FirstMember) || !holes.contains_key(to) {
            return members
                .get(hole)
                .or_else(|| pattern_of.get(hole))
                .copied()
                .or(Some(hole));
        }
        Some(hole)
    };
    let mut out = HoleLocations::default();
    // A location's origin along the part's axis *w*.
    let planned_origin = |from: &quiddity::dimensioning::Support, w: usize| PlannedOrigin {
        at: input.frame.to_world(from.at)[w],
        plane: from.plane,
        datum: from.feature.starts_with("datum:")
            || input
                .datums
                .iter()
                .any(|d| !d.faces.is_empty() && d.faces.iter().all(|f| from.faces.contains(f))),
    };
    // The levels: every plane the plan locates along a principal axis (a step height, a
    // shoulder, another principal plane), each from that axis's origin. A location to a bound
    // (the overall extent, which starts at the low end, and the planner's link from an interior
    // origin to an end) is no level.
    for r in required {
        let Kind::Location { from, to, .. } = &r.kind else {
            continue;
        };
        let Some(w) = r.kind.axis().and_then(part_axis) else {
            continue;
        };
        let at = input.frame.to_world(to.at)[w];
        let [lo, hi] = [a.envelope[0][w], a.envelope[1][w]];
        if r.pattern.is_some()
            || !["step:", "shoulder:", "plane:"]
                .iter()
                .any(|p| to.feature.starts_with(p))
            || (at - lo).abs() < 1e-4
            || (at - hi).abs() < 1e-4
        {
            continue;
        }
        out.level_origins[w].get_or_insert_with(|| planned_origin(from, w));
        out.levels.push(PlannedLevel {
            axis: w,
            at,
            nominal: r.nominal,
            count: r.count,
        });
    }
    // The origin of the plan's hole and pattern locations along each part axis.
    let mut origins: [Option<PlannedOrigin>; 3] = [None, None, None];
    for r in required {
        let Kind::Location { from, to, .. } = &r.kind else {
            continue;
        };
        if matches!(r.pattern, Some(PatternRole::Pitch { .. })) {
            continue;
        }
        let (Some(w), Some(id)) = (
            r.kind.axis().and_then(part_axis),
            owner(&to.feature, r.pattern.as_ref()),
        ) else {
            continue;
        };
        let origin = planned_origin(from, w);
        origins[w].get_or_insert_with(|| origin.clone());
        out.located.insert((id.to_string(), w), Ok(origin));
    }
    for c in conveyed {
        // `dim:<from>/to/<to>/<axis>`: the planner's feature IDs carry no `/`.
        let Some((to, j)) =
            c.id.split_once("/to/")
                .and_then(|(_, rest)| rest.rsplit_once('/'))
        else {
            continue;
        };
        let (Some(w), Some(id)) = (j.parse().ok().and_then(part_axis), owner(to, None)) else {
            continue;
        };
        let located = if c.by.is_empty() {
            Err(c.why.clone())
        } else {
            // Conveyed by another location (a coincident one, a pattern's): from the same
            // origin.
            let Some(origin) = origins[w].clone() else {
                continue;
            };
            Ok(origin)
        };
        out.located.entry((id.to_string(), w)).or_insert(located);
    }
    let inherited: Vec<_> = out
        .located
        .iter()
        .filter_map(|((id, w), l)| {
            let p = pattern_of.get(id.as_str())?;
            l.is_ok().then(|| ((p.to_string(), *w), l.clone()))
        })
        .collect();
    for (key, l) in inherited {
        out.located.entry(key).or_insert(l);
    }
    out.origins = origins;
    Some(out)
}

/// The overall extents quiddity's plan states, by the Analysis's axis: the length of each
/// location that spans the part's bounds along a principal axis of the planner's frame, that
/// axis mapped to the part's through the input's frame. None on an axis the plan states no
/// overall extent along, or whose planning axis is no axis of the part's.
pub(crate) fn overall(input: &Input, required: &[Required]) -> [Option<f64>; 3] {
    let near = |a: f64, b: f64| (a - b).abs() < 1e-4;
    let rows = [input.frame.x, input.frame.y, input.frame.z];
    let mut out = [None; 3];
    for r in required {
        let Kind::Location { from, to, .. } = &r.kind else {
            continue;
        };
        let Some(k) = r.kind.axis() else { continue };
        let [lo, hi] = [input.bounds[0][k], input.bounds[1][k]];
        let spans = (near(from.at[k], lo) && near(to.at[k], hi))
            || (near(from.at[k], hi) && near(to.at[k], lo));
        if !spans {
            continue;
        }
        if let Some(w) = (0..3).find(|&w| (rows[k][w].abs() - 1.).abs() < 1e-9) {
            out[w] = Some(r.nominal);
        }
    }
    out
}

/// draftwright's feature IDs by their faces, for naming what the planner supports.
pub(crate) struct FeatureIds(std::collections::BTreeMap<Vec<usize>, String>);

impl FeatureIds {
    pub(crate) fn new(a: &Analysis) -> Self {
        Self(
            a.features
                .iter()
                .map(|f| (f.faces.clone(), f.id.clone()))
                .collect(),
        )
    }

    /// The feature whose faces are exactly *support*'s.
    pub(crate) fn of(&self, support: &quiddity::dimensioning::Support) -> Option<&str> {
        let mut faces = support.faces.clone();
        faces.sort_unstable();
        faces.dedup();
        self.0.get(&faces).map(String::as_str)
    }
}

/// A hole's sizes as quiddity's plan states them, by draftwright's parameter names (the
/// planner's roles: `bore.diameter`, `bore.depth`, `counterbore.depth`, `far_steps.0.diameter`,
/// `mouth_chamfer.size`, …). A member of a pattern or of a group of identical holes has the
/// sizes its owner states for all of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HoleSizes {
    pub sizes: BTreeMap<String, f64>,
    /// The plan states no depth because the hole's bottom is unknown: its bore's extent is not
    /// an established blind drilling depth (quiddity's rule; decided for #578).
    pub unknown_bottom: bool,
    /// The direction the planner drills it, in the part's frame: its `mouth_chamfer` is at the
    /// end this points in from, `far_mouth_chamfer` at the other.
    pub direction: [f64; 3],
}

/// The sizes quiddity's plan states for each of *a*'s holes, by draftwright's feature ID, under
/// *process* (a Spec's, else the file's or the material's); *threaded* names the holes
/// (draftwright's IDs) a thread owns, which the planner then gives the threaded drilling depth
/// (`Input::threaded`). None when *a* has no planner input or quiddity refused to build one:
/// the holes keep draftwright's own sizes.
pub(crate) fn hole_sizes(
    a: &Analysis,
    process: Option<Process>,
    threaded: &std::collections::BTreeSet<&str>,
) -> Option<BTreeMap<String, HoleSizes>> {
    let spec = Spec {
        process,
        ..Spec::default()
    };
    let mut input = input(a, &spec)?.ok()?;
    let ids = FeatureIds::new(a);
    input.threaded = input
        .holes
        .iter()
        .filter(|h| ids.of(&h.support).is_some_and(|id| threaded.contains(id)))
        .map(|h| h.support.feature.clone())
        .collect();
    let (required, conveyed) = quiddity::dimensioning::plan(&input);
    let stated: BTreeMap<&str, &Required> = required
        .iter()
        .filter(|r| matches!(r.kind, Kind::Size { .. }))
        .map(|r| (r.id.as_str(), r))
        .collect();
    let by: BTreeMap<&str, &quiddity::dimensioning::Conveyed> =
        conveyed.iter().map(|c| (c.id.as_str(), c)).collect();
    // A size's nominal: its own requirement's, or the one requirement that conveys it (a
    // pattern's or a group's size states each member's), followed to the size stated.
    let nominal = |id: &str| {
        let mut id = id;
        for _ in 0..8 {
            if let Some(r) = stated.get(id) {
                return Some(r.nominal);
            }
            match by.get(id).map(|c| c.by.as_slice()) {
                Some([one]) => id = one,
                _ => return None,
            }
        }
        None
    };
    // A hole changed since the input was built (a Spec's correction, an edited Analysis) keeps
    // its own sizes: the plan was made from the hole as recognised.
    let recognised = a.planner_input.as_ref().map(|p| &p.holes);
    let unchanged = |id: &str| {
        recognised.is_none_or(|r| {
            r.is_empty()
                || a.features
                    .iter()
                    .find(|f| f.id == id)
                    .is_some_and(|f| r.get(id) == Some(&feature_key(f)))
        })
    };
    let mut out = BTreeMap::new();
    for h in &input.holes {
        let Some(id) = ids.of(&h.support).filter(|id| unchanged(id)) else {
            continue;
        };
        let prefix = format!("dim:{}/", h.support.feature);
        let mut sizes = HoleSizes::default();
        for size in stated.keys().copied().chain(by.keys().copied()) {
            // A size's role; a location from the hole (`…/to/…`) is not one.
            let Some(role) = size.strip_prefix(&prefix).filter(|r| !r.contains('/')) else {
                continue;
            };
            if let Some(v) = nominal(size) {
                sizes.sizes.insert(role.to_string(), v);
            }
        }
        sizes.unknown_bottom = by
            .get(format!("{prefix}bore.depth").as_str())
            .is_some_and(|c| c.by.is_empty() && c.why.starts_with("bottom is unknown"));
        let f = &input.frame;
        sizes.direction = [0, 1, 2]
            .map(|i| h.direction[0] * f.x[i] + h.direction[1] * f.y[i] + h.direction[2] * f.z[i]);
        out.insert(id.to_string(), sizes);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        /// The draft limits the planner's inputs were given, in order.
        pub(super) static SEEN: std::cell::RefCell<Vec<f64>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    /// A moulded Spec reaches the planner on the drawing's own path, through the dimension
    /// inventory cached per Analysis: planned after a machined drawing of the same Analysis in
    /// one retained session, its planner input has the 5° draft limit, and the machined drawing's
    /// has none.
    #[test]
    fn a_moulded_spec_reaches_the_planner_when_drawing() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/pmi/step/bracket_positions.step.gz");
        let (_, a) = crate::model::analyse_native(&path).unwrap();
        let moulded = Spec {
            process: Some(Process::Moulded),
            ..Spec::default()
        };
        for (spec, deg, fresh) in [
            (&Spec::default(), 0., true),
            (&moulded, 5., true),
            (&Spec::default(), 0., false),
        ] {
            SEEN.with(|s| s.borrow_mut().clear());
            crate::planning::with_retained(&a, || crate::model::plan(&a, spec)).unwrap();
            let seen = SEEN.with(|s| s.take());
            assert!(
                !fresh || !seen.is_empty(),
                "{:?}: the planner was not asked",
                spec.process
            );
            assert!(
                seen.iter().all(|&d| d == deg),
                "{:?}: {seen:?}",
                spec.process
            );
        }
    }

    #[test]
    fn only_moulded_and_cast_parts_allow_draft() {
        for (p, deg) in [
            (Process::Machined, 0.),
            (Process::Fdm, 0.),
            (Process::Resin, 0.),
            (Process::Powder, 0.),
            (Process::Metal, 0.),
            (Process::SheetMetal, 0.),
            (Process::Moulded, 5.),
            (Process::Cast, 5.),
        ] {
            assert_eq!(draft_angle_max_deg(p), deg, "{p:?}");
        }
        // A part whose process is not stated resolves to machined.
        assert_eq!(
            process::resolve(None, &Spec::default()).process,
            Process::Machined
        );
    }

    fn corpus() -> Option<std::path::PathBuf> {
        let corpus = std::env::var_os("DRAFTWRIGHT_CORPUS")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(|p| std::path::PathBuf::from(p).join("repos/quiddity/tests/corpus"))
            })
            .filter(|p| p.is_dir());
        if corpus.is_none() {
            assert!(
                std::env::var_os("DRAFTWRIGHT_CORPUS_REQUIRED").is_none_or(|v| v != "1"),
                "required corpus missing"
            );
        }
        corpus
    }

    /// Every hole the planner works with, alone or as a pattern member, is one of draftwright's
    /// recognised holes with exactly its faces, and the part's process sets the draft limit.
    #[test]
    fn the_planner_names_draftwright_holes_by_their_faces() {
        let Some(corpus) = corpus() else { return };
        for file in [
            "cadgenbench_inputs/cgb245.step",
            "gramel/string_post.step",
            "nist/nist_ctc_04_asme1_rd.stp",
            "nist/nist_ftc_10_asme1_rb.stp",
        ] {
            let (_, a) = crate::model::analyse_native(&corpus.join(file)).unwrap();
            let input = input(&a, &Spec::default()).unwrap().unwrap();
            assert_eq!(input.policy.draft_angle_max_deg, 0., "{file}");
            assert!(!input.holes.is_empty(), "{file}");
            let ids = FeatureIds::new(&a);
            assert_eq!(
                ids.0.len(),
                a.features.len(),
                "{file}: two features share faces"
            );
            let by_feature: BTreeMap<_, _> = input
                .holes
                .iter()
                .map(|h| {
                    let id = ids.of(&h.support);
                    assert!(
                        id.is_some_and(|id| id.starts_with("f:hole:")),
                        "{file}: {} on faces {:?} is {id:?}",
                        h.support.feature,
                        h.support.faces
                    );
                    (h.support.feature.as_str(), id)
                })
                .collect();
            for p in &input.patterns {
                for m in &p.members {
                    assert!(
                        by_feature.get(m.as_str()).is_some_and(Option::is_some),
                        "{file}: {m}"
                    );
                }
            }
        }
    }

    /// A moulded Spec sets the 5° draft limit on the stored input when the plan is made; the
    /// stored input keeps the limit of the process known at analysis time (machined: none).
    #[test]
    fn a_moulded_spec_allows_draft_at_plan_time() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/pmi/step/bracket_positions.step.gz");
        let (_, a) = crate::model::analyse_native(&path).unwrap();
        let stored = a.planner_input.as_ref().unwrap().input.as_ref().unwrap();
        assert_eq!(stored.policy.draft_angle_max_deg, 0.);
        let moulded = Spec {
            process: Some(Process::Moulded),
            ..Spec::default()
        };
        let planned = input(&a, &moulded).unwrap().unwrap();
        assert_eq!(planned.policy.draft_angle_max_deg, 5.);
        assert_eq!(
            input(&a, &Spec::default())
                .unwrap()
                .unwrap()
                .policy
                .draft_angle_max_deg,
            0.
        );
    }

    /// A native analysis carries the planner's input, built from its own recognition, and the
    /// input survives the Analysis's JSON unchanged and still current.
    #[test]
    fn a_native_analysis_carries_the_planners_input_through_json() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/pmi/step/bracket_positions.step.gz");
        let (_, a) = crate::model::analyse_native(&path).unwrap();
        let stored = a.planner_input.as_ref().unwrap();
        assert_eq!(stored.producer, quiddity::correspondence::PRODUCER);
        assert!(stored.refused.is_none());
        assert!(stale(&a).is_none());
        let read: Analysis = serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap();
        let back = read.planner_input.as_ref().unwrap();
        assert_eq!(back.recognition, stored.recognition);
        assert_eq!(back.input, stored.input);
        assert!(stale(&read).is_none());
        assert_eq!(
            input(&read, &Spec::default()).unwrap().unwrap(),
            input(&a, &Spec::default()).unwrap().unwrap()
        );
    }

    /// An input another quiddity built, or one built from another recognition than the
    /// Analysis's fingerprints record, is refused: the plan fails and says to analyse again.
    /// Spec corrections, which change the features but not the recognition, keep it current.
    #[test]
    fn a_stale_planner_input_is_refused() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/pmi/step/bracket_positions.step.gz");
        let (part, a) = crate::model::analyse_native(&path).unwrap();
        assert!(crate::model::plan(&a, &Spec::default()).is_ok());

        let mut other_quiddity = a.clone();
        other_quiddity.planner_input.as_mut().unwrap().producer = "quiddity 0.0.0".into();
        let mut other_recognition = a.clone();
        other_recognition.fingerprints.as_mut().unwrap().scale *= 2.;
        for (stale_a, says) in [
            (&other_quiddity, "built by quiddity 0.0.0"),
            (&other_recognition, "another recognition"),
        ] {
            let why = stale(stale_a).unwrap();
            assert!(
                why.contains(says) && why.contains("analyse the STEP file again"),
                "{why}"
            );
            assert!(input(stale_a, &Spec::default()).unwrap().is_err());
            let refused = crate::model::plan(stale_a, &Spec::default()).unwrap_err();
            assert_eq!(refused.message, why);
        }

        // Features from Python quiddity's JSON are not the input's recognition: it goes.
        let mut python = a.clone();
        python.fingerprints = None;
        assert!(stale(&python).is_some());
        let mut doc_only = a.clone();
        let doc = quiddity::recognition::document(
            &quiddity::correspondence::recognise(&part),
            part.faces.len(),
        );
        crate::model::recognise_document(&part, &mut doc_only, &doc).unwrap();
        assert!(doc_only.planner_input.is_none());
    }

    /// A part quiddity refuses to build the planner's input for is planned on draftwright's own
    /// values, and its plan says so once, with quiddity's reason (#628); a part the planner
    /// accepts says nothing of it.
    #[test]
    fn a_planner_refusal_is_reported_with_its_reason() {
        let refused = |a: &Analysis| -> Vec<String> {
            crate::model::plan(a, &Spec::default())
                .unwrap()
                .problems
                .into_iter()
                .filter(|p| p.code == "dimension_plan_refused")
                .map(|p| {
                    assert_eq!(p.severity, "info");
                    p.message
                })
                .collect()
        };
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/pmi/step/bracket_positions.step.gz");
        let (_, accepted) = crate::model::analyse_native(&path).unwrap();
        assert!(accepted.planner_input.as_ref().unwrap().input.is_some());
        assert!(refused(&accepted).is_empty());

        let Some(corpus) = corpus() else { return };
        let (_, a) =
            crate::model::analyse_native(&corpus.join("inventory_refusal/13975.step.gz")).unwrap();
        let why = a.planner_input.as_ref().unwrap().refused.clone().unwrap();
        assert!(why.contains("unmeasured-face"), "{why}");
        let messages = refused(&a);
        assert_eq!(messages.len(), 1, "{messages:?}");
        assert!(
            messages[0].contains("refused") && messages[0].contains(&why),
            "{}",
            messages[0]
        );
    }

    /// The overall sizes are the plan's: on a prismatic corpus part each of the three is the
    /// length of the plan's location spanning the part's bounds along that axis.
    #[test]
    fn the_overall_sizes_are_the_plans() {
        let Some(corpus) = corpus() else { return };
        for file in [
            "cadgenbench_inputs/cgb245.step",
            "nist/nist_ctc_04_asme1_rd.stp",
        ] {
            let (_, a) = crate::model::analyse_native(&corpus.join(file)).unwrap();
            let input = input(&a, &Spec::default()).unwrap().unwrap();
            let (required, _) = quiddity::dimensioning::plan(&input);
            let planned = overall(&input, &required);
            let (wants, ..) = super::super::wants(&a);
            for (k, name) in super::super::envelope::NAMES.iter().enumerate() {
                let q = planned[k].unwrap_or_else(|| panic!("{file}: no planned {name}"));
                let w = wants
                    .iter()
                    .find(|w| w.id == super::super::want_id("envelope", &format!("{name}.length")))
                    .unwrap_or_else(|| panic!("{file}: no {name}"));
                assert_eq!(w.value.to_bits(), q.to_bits(), "{file}: {name}");
                assert_eq!(
                    w.measurements[0].value.to_bits(),
                    q.to_bits(),
                    "{file}: {name}"
                );
                let boxed = a.envelope[1][k] - a.envelope[0][k];
                assert!(
                    (q - boxed).abs() < 1e-6,
                    "{file}: {name} {q} vs box {boxed}"
                );
            }
        }
    }

    /// The file's datums reach the planner on the faces its PMI names.
    #[test]
    fn the_planner_gets_the_files_datums() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/pmi/step/bracket_positions.step.gz");
        let (_, a) = crate::model::analyse_native(&path).unwrap();
        let Some(Reading::Read(report)) = &a.pmi else {
            panic!("no PMI read")
        };
        let expected: Vec<_> = report
            .records
            .iter()
            .filter(|r| r.category == Category::Datum)
            .map(|r| (r.label.clone(), r.faces.clone()))
            .collect();
        assert_eq!(expected.len(), 3);
        let input = input(&a, &Spec::default()).unwrap().unwrap();
        let got: Vec<_> = input
            .datums
            .iter()
            .map(|d| (d.label.clone(), d.faces.clone()))
            .collect();
        assert_eq!(got, expected);
    }

    /// The hole locations of *a*'s drawing inventory along part axis *k*: (ID, origin station,
    /// value).
    fn located(wants: &[crate::dims::Want], k: usize) -> Vec<(String, f64, f64)> {
        let parameter = format!("location.length.{}", AXES[k]);
        wants
            .iter()
            .filter(|w| w.id.ends_with(&format!("/{parameter}")))
            .filter_map(|w| match w.shape {
                crate::dims::Shape::Linear { a, axis, .. } if axis == k => {
                    Some((w.id.clone(), a[k], w.value))
                }
                _ => None,
            })
            .collect()
    }

    /// cadgenbench 245's front (its low y side) is only the tangent of a round end and its back
    /// is flat: quiddity's planner measures its hole locations in y from the back face (decided
    /// for #578: "the other end"), where draftwright measured them from the tangent; x stays on
    /// the left face. A Spec's `origin/y: min` reaches the planner as its minimum and keeps the
    /// front.
    #[test]
    fn hole_locations_move_to_the_planners_origin_and_a_spec_origin_is_kept() {
        let Some(corpus) = corpus() else { return };
        let (_, a) =
            crate::model::analyse_native(&corpus.join("cadgenbench_inputs/cgb245.step")).unwrap();
        let [lo, hi] = a.envelope;
        let planned = hole_locations(&a, &Spec::default()).unwrap();
        let y = planned.origins[1].as_ref().unwrap();
        assert!(y.plane && !y.datum, "{y:?}");
        assert!((y.at - hi[1]).abs() < 1e-6, "{} vs {}", y.at, hi[1]);
        let x = planned.origins[0].as_ref().unwrap();
        assert!(x.plane && (x.at - lo[0]).abs() < 1e-6, "{x:?}");

        let (wants, ..) = super::super::wants(&a);
        let ys = located(&wants, 1);
        assert!(!ys.is_empty());
        for (id, from, value) in &ys {
            assert!((from - hi[1]).abs() < 1e-6, "{id}: from {from}");
            let w = wants.iter().find(|w| &w.id == id).unwrap();
            let crate::dims::Shape::Linear { b, .. } = w.shape else {
                unreachable!()
            };
            assert!((value - (hi[1] - b[1])).abs() < 1e-9, "{id}: {value}");
            assert!(w.basis.contains("from the part's back face"), "{}", w.basis);
        }
        for (id, from, _) in located(&wants, 0) {
            assert!((from - lo[0]).abs() < 1e-6, "{id}: from {from}");
        }

        let spec: Spec =
            serde_json::from_value(serde_json::json!({"origin": {"y": "min"}})).unwrap();
        let input = input(&a, &spec).unwrap().unwrap();
        let (j, reversed) = planning_axis(&input, 1).unwrap();
        assert_eq!(
            input.policy.origins[j],
            if reversed {
                Origin::Maximum
            } else {
                Origin::Minimum
            }
        );
        let kept = hole_locations(&a, &spec).unwrap();
        assert!((kept.origins[1].as_ref().unwrap().at - lo[1]).abs() < 1e-6);
        let (wants, ..) = super::super::pmi_policy::wants(&a, &spec);
        let ys = located(&wants, 1);
        assert!(!ys.is_empty());
        for (id, from, _) in ys {
            assert!((from - lo[1]).abs() < 1e-6, "{id}: from {from}");
        }
    }

    /// bracket_positions' semantic PMI places datums A, B and C: they reach the planner, its
    /// hole locations measure from them, and the drawing's origin pass measures them from the
    /// same datums, as before.
    #[test]
    fn a_pmi_parts_datums_own_its_hole_location_origins() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/pmi/step/bracket_positions.step.gz");
        let (_, a) = crate::model::analyse_native(&path).unwrap();
        let planned = hole_locations(&a, &Spec::default()).unwrap();
        let datum: Vec<usize> = (0..3)
            .filter(|&k| planned.origins[k].as_ref().is_some_and(|o| o.datum))
            .collect();
        assert!(!datum.is_empty(), "{:?}", planned.origins);
        let spec = Spec::default();
        let point = super::super::pmi_policy::origin_point(&a, &spec);
        for &k in &datum {
            let o = planned.origins[k].as_ref().unwrap();
            assert!((o.at - point[k]).abs() < 1e-6, "{k}: {o:?} vs {}", point[k]);
        }
        let (wants, ..) = super::super::pmi_policy::wants(&a, &spec);
        for &k in &datum {
            for (id, from, _) in located(&wants, k) {
                assert!((from - point[k]).abs() < 1e-6, "{id}: from {from}");
                let w = wants.iter().find(|w| w.id == id).unwrap();
                assert!(w.basis.contains("measured from datum"), "{}", w.basis);
            }
        }
    }

    /// One origin per axis (decided for #578: length origins are the planner's): where the plan
    /// locates cadgenbench 245's holes in y from its back face, the slots' locations in y, which
    /// draftwright measured from the front tangent, are measured from the back face too. NIST
    /// CTC-04 (rd)'s holes in z move to the top face, and so do its six step levels, with the
    /// plan's values (#578's step 5; they were heights from the bottom face).
    #[test]
    fn draftwright_families_follow_the_planned_origin_of_their_axis() {
        let Some(corpus) = corpus() else { return };
        let (_, a) =
            crate::model::analyse_native(&corpus.join("cadgenbench_inputs/cgb245.step")).unwrap();
        let [lo, hi] = a.envelope;
        let (wants, ..) = super::super::wants(&a);
        let slots: Vec<_> = wants
            .iter()
            .filter(|w| w.id.starts_with("d:f:slot:"))
            .filter_map(|w| match w.shape {
                crate::dims::Shape::Linear { a: p, axis: 1, .. }
                    if w.measurements
                        .iter()
                        .all(|m| m.parameter.starts_with("location")) =>
                {
                    Some((w, p[1]))
                }
                _ => None,
            })
            .collect();
        assert!(!slots.is_empty());
        for (w, from) in slots {
            assert!(
                (from - hi[1]).abs() < 1e-6,
                "{}: from {from}, not {}",
                w.id,
                lo[1]
            );
            assert!(
                w.basis.contains("from the part's back face")
                    && !w.basis.contains("from the part's front face"),
                "{}",
                w.basis
            );
        }

        let (_, a) =
            crate::model::analyse_native(&corpus.join("nist/nist_ctc_04_asme1_rd.stp")).unwrap();
        let top = a.envelope[1][2];
        let (wants, ..) = super::super::wants(&a);
        let holes: Vec<_> = wants
            .iter()
            .filter(|w| {
                w.measurements
                    .iter()
                    .any(|m| m.feature.starts_with("f:hole") && m.parameter.starts_with("location"))
            })
            .filter_map(|w| match w.shape {
                crate::dims::Shape::Linear { a: p, axis: 2, .. } => Some((&w.id, p[2])),
                _ => None,
            })
            .collect();
        assert!(!holes.is_empty());
        for (id, from) in holes {
            assert!((from - top).abs() < 1e-6, "{id}: from {from}");
        }
        let levels: Vec<_> = wants
            .iter()
            .filter(|w| {
                w.measurements
                    .iter()
                    .any(|m| m.parameter.starts_with("step_height.length."))
            })
            .filter_map(|w| match w.shape {
                crate::dims::Shape::Linear { a: p, axis: 2, .. } => Some((&w.id, p[2])),
                _ => None,
            })
            .collect();
        assert_eq!(levels.len(), 6, "{levels:?}");
        for (id, from) in levels {
            assert!((from - top).abs() < 1e-6, "{id}: from {from}");
        }
        // The plan's heights from the top face; draftwright's from the bottom face (100.604
        // below the top) were 10.604, 60.604, 85.729, 86.854, 100.604 and 114.793.
        let mut heights: Vec<(String, f64)> = wants
            .iter()
            .filter(|w| w.id.starts_with("d:step_level/step_height.length."))
            .map(|w| (w.terms.join(" "), w.value))
            .collect();
        heights.sort_by(|a, b| a.1.total_cmp(&b.1));
        let terms: Vec<&str> = heights.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(
            terms,
            ["15.811", "30", "43.75", "44.875", "70", "120"],
            "{heights:?}"
        );
    }

    /// A Spec's stated origin keeps NIST CTC-04 (rd)'s levels and holes in z on the bottom face:
    /// the planner is given it as its minimum, and the levels keep draftwright's heights.
    #[test]
    fn a_spec_origin_keeps_the_levels_on_its_face() {
        let Some(corpus) = corpus() else { return };
        let (_, a) =
            crate::model::analyse_native(&corpus.join("nist/nist_ctc_04_asme1_rd.stp")).unwrap();
        let bottom = a.envelope[0][2];
        let spec: Spec =
            serde_json::from_value(serde_json::json!({"origin": {"z": "min"}})).unwrap();
        let planned = hole_locations(&a, &spec).unwrap();
        let o = planned.axis_origin(2).unwrap();
        assert!((o.at - bottom).abs() < 1e-6, "{o:?}");
        let (wants, ..) = super::super::pmi_policy::wants(&a, &spec);
        let mut heights: Vec<(String, f64)> = wants
            .iter()
            .filter(|w| w.id.starts_with("d:step_level/step_height.length."))
            .filter_map(|w| match w.shape {
                crate::dims::Shape::Linear { a: p, axis: 2, .. } => {
                    assert!((p[2] - bottom).abs() < 1e-6, "{}: from {}", w.id, p[2]);
                    Some((w.terms.join(" "), w.value))
                }
                _ => None,
            })
            .collect();
        heights.sort_by(|a, b| a.1.total_cmp(&b.1));
        let terms: Vec<&str> = heights.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(
            terms,
            ["10.604", "60.604", "85.729", "86.854", "100.604", "114.793"]
        );
    }

    /// bracket_positions' semantic PMI places datums: on an axis a datum controls, its step
    /// levels are measured from that datum, not from the plan's origin.
    #[test]
    fn a_pmi_parts_datums_own_its_levels() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/pmi/step/bracket_positions.step.gz");
        let (_, a) = crate::model::analyse_native(&path).unwrap();
        let spec = Spec::default();
        let axes = super::super::pmi_policy::datum_axes(&a, &spec);
        let point = super::super::pmi_policy::origin_point(&a, &spec);
        let (wants, ..) = super::super::pmi_policy::wants(&a, &spec);
        let mut seen = 0;
        for w in wants.iter().filter(|w| {
            w.measurements.iter().all(|m| {
                m.parameter.starts_with("step_height.") || m.parameter.starts_with("step_position.")
            }) && !w.measurements.is_empty()
        }) {
            let crate::dims::Shape::Linear { a: p, axis: k, .. } = w.shape else {
                continue;
            };
            if !axes[k] {
                continue;
            }
            seen += 1;
            assert!(
                (p[k] - point[k]).abs() < 1e-6,
                "{}: from {} not the datum's {}",
                w.id,
                p[k],
                point[k]
            );
            assert!(w.basis.contains("datum"), "{}", w.basis);
        }
        assert!(seen > 0, "no level on a datum axis");
    }

    /// A turned part's axial levels are measured from the end the plan measures that axis's
    /// planes from: gramel's string post from its low end, the plane the planner's origin lies
    /// on (draftwright measured them from its larger, high end: 6.5 and 7.6, now 8.3 and 13.8).
    #[test]
    fn a_turned_parts_axial_levels_follow_the_planned_end() {
        let Some(corpus) = corpus() else { return };
        let (_, a) = crate::model::analyse_native(&corpus.join("gramel/string_post.step")).unwrap();
        let (k, end) = super::super::turned::axial_datum(&a, &Spec::default()).unwrap();
        assert_eq!(k, 2);
        let planned = hole_locations(&a, &Spec::default()).unwrap();
        let o = planned.level_origins[2].as_ref().unwrap();
        assert!(o.plane && (o.at - a.envelope[0][2]).abs() < 1e-6, "{o:?}");
        assert!((end - o.at).abs() < 1e-9, "{end} vs {o:?}");
        let (wants, ..) = super::super::wants(&a);
        let mut positions: Vec<(String, f64)> = wants
            .iter()
            .filter(|w| w.id.ends_with("/step_position.length"))
            .filter_map(|w| match w.shape {
                crate::dims::Shape::Linear { a: p, axis: 2, .. } => {
                    assert!((p[2] - end).abs() < 1e-9, "{}: from {}", w.id, p[2]);
                    assert!(w.basis.contains("from the low flat end"), "{}", w.basis);
                    Some((w.terms.join(" "), w.value))
                }
                _ => None,
            })
            .collect();
        positions.sort_by(|a, b| a.1.total_cmp(&b.1));
        let terms: Vec<&str> = positions.iter().map(|(t, _)| t.as_str()).collect();
        // The last rung is reference: the head band at draftwright's own (larger flat) end keeps
        // its 1 mm length (Paul, #578 step 5), and the overall length less it states 13.8.
        assert_eq!(terms, ["8.3", "(13.8)"]);
        let head = wants
            .iter()
            .find(|w| w.id == "d:f:turned_step:f9/step.length")
            .expect("the head band's own length");
        assert_eq!(head.terms, ["1"]);
    }

    /// A Spec origin at a turned part's other end moves the plan's level origin there, and the
    /// profile's datum end and baseline rungs follow it, as the holes' axial locations do (#625):
    /// gramel's string post under `origin/z: max` is measured from its high end (draftwright
    /// kept the default plan's low end for the rungs, 7.2 and 6.5, while its hole was located
    /// from the high end). Each Spec gets its own datum on one Analysis in one planning session.
    #[test]
    fn a_spec_origin_moves_a_turned_profiles_datum_end_with_the_holes() {
        let Some(corpus) = corpus() else { return };
        let (_, a) = crate::model::analyse_native(&corpus.join("gramel/string_post.step")).unwrap();
        let [lo, hi] = a.envelope;
        let spec: Spec =
            serde_json::from_value(serde_json::json!({"origin": {"z": "max"}})).unwrap();
        crate::planning::with(&a, || {
            let planned = hole_locations(&a, &spec).unwrap();
            let o = planned.level_origins[2].as_ref().unwrap();
            assert!(o.plane && (o.at - hi[2]).abs() < 1e-6, "{o:?}");
            // The memo keeps each Spec's datum: the default's low end, the Spec's high end,
            // asked again once both are held.
            for _ in 0..2 {
                let (k, end) = super::super::turned::axial_datum(&a, &Spec::default()).unwrap();
                assert!(k == 2 && (end - lo[2]).abs() < 1e-9, "default: {end}");
                let (k, end) = super::super::turned::axial_datum(&a, &spec).unwrap();
                assert!(k == 2 && (end - hi[2]).abs() < 1e-9, "origin/z max: {end}");
            }
            let (wants, ..) = super::super::pmi_policy::wants(&a, &spec);
            let mut rungs: Vec<(&str, f64)> = wants
                .iter()
                .filter(|w| {
                    w.id.starts_with("d:f:turned_step:")
                        && w.basis.contains("the profile's baseline")
                })
                .filter_map(|w| match w.shape {
                    crate::dims::Shape::Linear {
                        a: p,
                        b: q,
                        axis: 2,
                        ..
                    } => {
                        assert!(
                            [p[2], q[2]].iter().any(|e| (e - hi[2]).abs() < 1e-9),
                            "{}: {} to {}",
                            w.id,
                            p[2],
                            q[2]
                        );
                        assert!(w.basis.contains("the high flat end"), "{}", w.basis);
                        Some((w.terms[0].as_str(), w.value))
                    }
                    _ => None,
                })
                .collect();
            rungs.sort_by(|a, b| a.1.total_cmp(&b.1));
            let terms: Vec<&str> = rungs.iter().map(|r| r.0).collect();
            assert_eq!(terms, ["1", "6.5", "7.6"]);
            let overall = wants
                .iter()
                .find(|w| w.id == "d:envelope/height.length")
                .unwrap();
            assert!(
                overall.basis.contains("baseline from the high flat end"),
                "{}",
                overall.basis
            );
            let holes = located(&wants, 2);
            assert!(!holes.is_empty());
            for (id, from, _) in holes {
                assert!((from - hi[2]).abs() < 1e-9, "{id}: from {from}");
            }
        });
    }

    /// A pattern the plan locates through a member other than its first, or conveys by a
    /// location to another hole at the same station, is located from the plan's origin: NIST
    /// FTC-10 (rb)'s patterns f178 and f200 in z, CTC-02 (rc)'s f41 in y.
    #[test]
    fn a_pattern_located_through_a_member_or_a_shared_station_takes_the_planned_origin() {
        let Some(corpus) = corpus() else { return };
        for (file, pattern, k) in [
            ("nist/nist_ftc_10_asme1_rb.stp", "f:hole_pattern:f178", 2),
            ("nist/nist_ftc_10_asme1_rb.stp", "f:hole_pattern:f200", 2),
            ("nist/nist_ctc_02_asme1_rc.stp", "f:hole_pattern:f41", 1),
        ] {
            let (_, a) = crate::model::analyse_native(&corpus.join(file)).unwrap();
            let planned = hole_locations(&a, &Spec::default()).unwrap();
            let located = planned.located.get(&(pattern.to_string(), k));
            let origin = planned.origins[k].as_ref().unwrap();
            match located {
                Some(Ok(o)) => assert!((o.at - origin.at).abs() < 1e-9, "{file} {pattern}: {o:?}"),
                other => panic!("{file} {pattern} along {}: {other:?}", AXES[k]),
            }
        }
    }

    /// A plan's hole table, by its ID, with each row's cells by feature.
    fn table<'p>(plan: &'p crate::model::Plan, id: &str) -> &'p crate::hole_table::HoleTable {
        plan.hole_tables
            .iter()
            .find(|t| t.id == id)
            .unwrap_or_else(|| panic!("no {id}"))
    }

    /// A schedule cell's number (`-139.482`, `−34 / −Z`'s `−34`).
    fn number(cell: &str) -> f64 {
        let n = cell.split(" / ").next().unwrap().replace('−', "-");
        n.parse().unwrap_or_else(|_| panic!("{cell}"))
    }

    /// The plan's location of *feature* along part axis *k* ([`located`]'s want).
    fn location<'w>(
        wants: &'w [crate::dims::Want],
        feature: &str,
        k: usize,
    ) -> Option<&'w crate::dims::Want> {
        let parameter = format!("location.length.{}", AXES[k]);
        wants.iter().find(|w| {
            w.measurements
                .iter()
                .any(|m| m.feature == feature && m.parameter == parameter)
        })
    }

    /// #618: NIST CTC-05's plan-view hole table measures X and Y from the origin the plan's hole
    /// locations measure from (in y the front side, the tangent of its round face there, since
    /// #612), and f46's Y is the plan's `location.length.y`, 2.250.
    #[test]
    fn ctc05s_hole_table_measures_from_the_planned_origin() {
        let Some(corpus) = corpus() else { return };
        let (_, a) =
            crate::model::analyse_native(&corpus.join("nist/nist_ctc_05_asme1_rd.stp")).unwrap();
        let planned = hole_locations(&a, &Spec::default()).unwrap();
        let plan = crate::model::plan_recovered(&a, &Spec::default()).unwrap();
        let t = table(&plan, "hole_schedule_plan");
        let origin = t.origin.unwrap();
        for k in [0, 1] {
            let o = planned.axis_origin(k).unwrap();
            assert!(!o.datum, "{o:?}");
            assert!(
                (origin[k] - o.at).abs() < 1e-6,
                "{}: {origin:?} vs {o:?}",
                AXES[k]
            );
        }
        let (wants, ..) = super::super::wants(&a);
        let y = location(&wants, "f:hole:f46", 1).unwrap();
        assert!(
            y.basis.contains("from the part's front side"),
            "{}",
            y.basis
        );
        // The sheet is in inches; the plan's locations are in millimetres.
        assert!(!plan.sheet.units.is_mm());
        let row = t.rows.iter().find(|r| r.feature == "f:hole:f46").unwrap();
        assert_eq!(row.cells[3], "2.250");
        assert!(
            (number(&row.cells[3]) * 25.4 - y.value).abs() < 1e-6,
            "{}",
            y.value
        );
        // Every row the plan locates by a location of its own agrees with it.
        let mut checked = 0;
        for r in &t.rows {
            for (k, cell) in [(0, &r.cells[2]), (1, &r.cells[3])] {
                if let Some(w) = location(&wants, &r.feature, k) {
                    let v = number(cell) * 25.4;
                    assert!(
                        (v - w.value).abs() < 0.0127,
                        "{} {cell} vs {}",
                        r.feature,
                        w.value
                    );
                    checked += 1;
                }
            }
        }
        assert!(checked > 10, "{checked}");
    }

    /// #618: cadgenbench 245's plan-view hole table measures from the plan's origin of each
    /// axis: Y from the back face, as the plan's y locations (so each row's Y is that location
    /// behind the origin), and its Z column, the entry planes, from the top face the plan
    /// measures its levels from, as depths into the part since that face is toward the reader
    /// (main measured both from the minimum corner: 28.875 and 3.226 where the plan states
    /// 139.482 and 34). The table names that origin.
    #[test]
    fn cgb245s_hole_table_measures_from_the_planned_origin_of_each_axis() {
        let Some(corpus) = corpus() else { return };
        let (_, a) =
            crate::model::analyse_native(&corpus.join("cadgenbench_inputs/cgb245.step")).unwrap();
        let [lo, hi] = a.envelope;
        let planned = hole_locations(&a, &Spec::default()).unwrap();
        let plan = crate::model::plan_recovered(&a, &Spec::default()).unwrap();
        let t = table(&plan, "hole_schedule_plan");
        let origin = t.origin.unwrap();
        for k in 0..3 {
            let o = planned.axis_origin(k).unwrap();
            assert!(
                (origin[k] - o.at).abs() < 1e-6,
                "{}: {origin:?} vs {o:?}",
                AXES[k]
            );
        }
        assert!((origin[0] - lo[0]).abs() < 1e-6, "{origin:?}");
        assert!((origin[1] - hi[1]).abs() < 1e-6, "{origin:?}");
        assert!((origin[2] - hi[2]).abs() < 1e-6, "{origin:?}");
        assert!(
            t.basis.contains(
                "; origin: x: box minimum, y: the part's back face, z: the part's top face;"
            ),
            "{}",
            t.basis
        );
        assert!(
            t.basis
                .contains("; entry Z is depth into the part from the part's top face"),
            "{}",
            t.basis
        );
        let (wants, ..) = super::super::wants(&a);
        let read: BTreeMap<_, _> = crate::bridge::holes::read(&a)
            .into_iter()
            .filter_map(|(f, h)| Some((f.id.clone(), h.ok()?)))
            .collect();
        let mut checked = 0;
        for r in &t.rows {
            if let Some(y) = location(&wants, &r.feature, 1) {
                assert!(y.basis.contains("from the part's back face"), "{}", y.basis);
                let v = number(&r.cells[3]);
                assert!((v + y.value).abs() < 5e-4, "{}: {:?}", r.feature, r.cells);
                checked += 1;
            }
            // The entry plane, a depth into the part from the top face (the face toward the
            // reader, so positive inward, Paul's ruling on #618) at the hole's own mouth.
            let h = &read[&r.feature];
            let mouth = h.at[2] - h.direction[2] * h.opening_offset();
            let z = number(&r.cells[4]);
            assert!(z >= -1e-9, "{}: {:?}", r.feature, r.cells);
            assert!(
                (z - (hi[2] - mouth)).abs() < 5e-4,
                "{}: {:?}",
                r.feature,
                r.cells
            );
        }
        assert!(checked > 3, "{checked}");
    }
}
