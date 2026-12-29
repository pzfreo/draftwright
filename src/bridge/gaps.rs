//! Recesses quiddity sizes but refuses as section recesses.
//!
//! quiddity keeps a recess whose supports are curved or shared (`unsupported_support_geometry`)
//! as a `Pocket`, and gives the unified projection only a
//! `SectionRecessRefusal`. draftwright reads the projection, so the slits in the end of a tube
//! left the drawing with no width and no depth.
//!
//! The pocket record alone is not enough to draw from. Its `length` runs to wherever the walls
//! stop, its walls may be two flats of a rounded opening, and some are the outside of a raised
//! pad. So each is proved again on its own faces: two walls that mirror each other stand on one
//! flat floor, end level at a flat mouth, and turn an outside corner everywhere else. That is a
//! `RectangularThroughNotch`, which draftwright already draws: a width, a depth and a position,
//! no length. Those in line with one another (a slit right across a tube) are one.
//!
//! Anything else keeps its refusal, which lint reports.
use std::collections::BTreeSet;

use haecceity::Part;
use haecceity::geom::{Curve, Surface, V3};
use quiddity::recognition::{RecognitionDocument, Record};
use serde_json::{Map, Value, json};

use super::holes::principal;

const TOL: f64 = 1e-6;

/// A planar face square to the axes: the axis and sign of its outward normal, and its box.
#[derive(Clone, Copy)]
struct Flat {
    axis: usize,
    sign: f64,
    lo: [f64; 3],
    hi: [f64; 3],
}

fn flat(part: &Part, face: usize) -> Option<Flat> {
    let f = part.faces.get(face)?;
    let Surface::Plane { frame } = &f.surface else {
        return None;
    };
    let axis = principal(frame.z)?;
    let sign = frame.z[axis].signum() * if f.reversed { -1.0 } else { 1.0 };
    let b = part.face_bounds(face);
    Some(Flat {
        axis,
        sign,
        lo: b.min,
        hi: b.max,
    })
}

/// A wall of a gap, and where its floor and its mouth are along the depth.
struct Wall {
    flat: Flat,
    foot: f64,
    mouth: f64,
    /// Its corners, without the coordinate across the gap.
    corners: Vec<[f64; 2]>,
}

/// *face* as a wall that stands on *floor* and is free all round otherwise. It meets the floor
/// in a straight edge, ends in a straight edge at a face square to the depth, and turns an
/// outside corner at every other edge, so nothing closes the gap there.
fn wall(part: &Part, face: usize, floor: usize) -> Option<Wall> {
    let (w, base) = (flat(part, face)?, flat(part, floor)?);
    let d = base.axis;
    let [ring] = &part.faces[face].loops[..] else {
        return None;
    };
    if w.axis == d || ring.vertex.is_some() {
        return None;
    }
    let (foot, mouth) = if base.sign > 0.0 {
        (w.lo[d], w.hi[d])
    } else {
        (w.hi[d], w.lo[d])
    };
    if !level(foot, base.lo[d]) || level(foot, mouth) {
        return None;
    }
    // Which way round its outline runs, seen against its outward normal.
    let (u, v) = ((w.axis + 1) % 3, (w.axis + 2) % 3);
    let points: Vec<V3> = ring
        .edges
        .iter()
        .flat_map(|&(e, forward)| {
            let mut p = part.edges[e].samples.clone();
            if !forward {
                p.reverse();
            }
            p
        })
        .collect();
    let area: f64 = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(a, b)| a[u] * b[v] - b[u] * a[v])
        .sum();
    let turn = area.signum();
    let (mut stands, mut ends) = (false, false);
    for &(e, forward) in &ring.edges {
        let edge = &part.edges[e];
        let at = |k: f64| level(edge.start[d], k) && level(edge.end[d], k);
        let straight = matches!(edge.curve, Curve::Line { .. });
        let mut beyond = (0..part.faces.len()).filter(|&f| {
            f != face
                && part.faces[f]
                    .loops
                    .iter()
                    .any(|l| l.edges.iter().any(|&(x, _)| x == e))
        });
        let (Some(next), None) = (beyond.next(), beyond.next()) else {
            return None;
        };
        if next == floor {
            stands |= straight && at(foot);
            continue;
        }
        // The middle of the edge: a point on it, and the way it runs there.
        let middle = (edge.samples.len() / 2).checked_sub(1)?;
        let (a, b) = (edge.samples[middle], edge.samples[middle + 1]);
        let way = if forward { turn } else { -turn };
        // Out of the wall, in its plane.
        let mut out = [0.0; 3];
        out[u] = way * (b[v] - a[v]);
        out[v] = -way * (b[u] - a[u]);
        let normal = part.outward_at(next, b)?;
        if (0..3).map(|k| out[k] * normal[k]).sum::<f64>() <= 0.0 {
            return None;
        }
        ends |= straight
            && at(mouth)
            && flat(part, next).is_some_and(|m| m.axis == d && m.sign == base.sign);
    }
    let mut corners: Vec<[f64; 2]> = ring
        .edges
        .iter()
        .flat_map(|&(e, _)| [part.edges[e].start, part.edges[e].end])
        .map(|p| [p[u], p[v]])
        .collect();
    corners.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    (stands && ends).then_some(Wall {
        flat: w,
        foot,
        mouth,
        corners,
    })
}

fn level(a: f64, b: f64) -> bool {
    (a - b).abs() <= TOL
}

/// *a* and *b* face each other across a gap, one the mirror of the other: the coordinates of the
/// lower and the higher.
fn facing(a: &Wall, b: &Wall) -> Option<[f64; 2]> {
    let k = a.flat.axis;
    let (low, high) = if a.flat.lo[k] < b.flat.lo[k] {
        (&a.flat, &b.flat)
    } else {
        (&b.flat, &a.flat)
    };
    let near = |p: &[f64; 2], q: &[f64; 2]| level(p[0], q[0]) && level(p[1], q[1]);
    (b.flat.axis == k
        && low.sign > 0.0
        && high.sign < 0.0
        && high.lo[k] - low.lo[k] > TOL
        && level(a.foot, b.foot)
        && level(a.mouth, b.mouth)
        && a.corners.len() == b.corners.len()
        && a.corners
            .iter()
            .all(|p| b.corners.iter().any(|q| near(p, q)))
        && b.corners
            .iter()
            .all(|p| a.corners.iter().any(|q| near(p, q))))
    .then(|| [low.lo[k], high.lo[k]])
}

/// Two facing walls on a floor, open at both ends of their run.
struct Gap {
    body: Value,
    wide: usize,
    deep: usize,
    across: [f64; 2],
    foot: f64,
    mouth: f64,
    run: [f64; 2],
    faces: Vec<usize>,
}

impl Gap {
    fn read(part: &Part, body: Value, walls: [usize; 2], floor: usize) -> Option<Gap> {
        let (a, b) = (wall(part, walls[0], floor)?, wall(part, walls[1], floor)?);
        let across = facing(&a, &b)?;
        let deep = flat(part, floor)?.axis;
        let run = 3 - a.flat.axis - deep;
        Some(Gap {
            body,
            wide: a.flat.axis,
            deep,
            across,
            foot: a.foot,
            mouth: a.mouth,
            run: [a.flat.lo[run], a.flat.hi[run]],
            faces: walls.to_vec(),
        })
    }

    /// The same section, further along the same run.
    fn in_line(&self, o: &Gap) -> bool {
        self.body == o.body
            && self.wide == o.wide
            && self.deep == o.deep
            && level(self.across[0], o.across[0])
            && level(self.across[1], o.across[1])
            && level(self.foot, o.foot)
            && level(self.mouth, o.mouth)
    }

    fn record(mut self, n: usize) -> Record {
        let run = 3 - self.wide - self.deep;
        let unit = |k: usize, v: f64| {
            let mut e = [0.0; 3];
            e[k] = v;
            e
        };
        let mut at = [0.0; 3];
        at[self.wide] = 0.5 * (self.across[0] + self.across[1]);
        at[self.deep] = self.foot;
        at[run] = 0.5 * (self.run[0] + self.run[1]);
        self.faces.sort_unstable();
        self.faces.dedup();
        Record::new(
            format!("rectangular_through_notches/{n}"),
            "rectangular_through_notches".into(),
            "RectangularThroughNotch".into(),
            self.faces,
            object(json!({
                "axis": unit(run, 1.0),
                "opening": unit(self.deep, (self.mouth - self.foot).signum()),
                "at": at,
                "width": self.across[1] - self.across[0],
                "depth": (self.mouth - self.foot).abs(),
                "thickness": self.run[1] - self.run[0],
                "corner_radius": null,
            })),
        )
    }
}

fn object(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

/// Reads each refused recess of *doc* that its faces prove to be a gap, in place of its refusal.
pub(crate) fn restore(part: &Part, doc: &mut RecognitionDocument) {
    let pockets: BTreeSet<Vec<usize>> = doc
        .records
        .iter()
        .filter(|r| r.family == "pockets")
        .map(|r| r.faces.clone())
        .collect();
    let mut gaps: Vec<Gap> = Vec::new();
    doc.records.retain(|r| {
        let Some(gap) = refused(r)
            .filter(|(walls, ..)| pockets.contains(walls.as_slice()))
            .and_then(|(walls, floor, body)| Gap::read(part, body, walls, floor))
        else {
            return true;
        };
        match gaps.iter_mut().find(|g| g.in_line(&gap)) {
            Some(g) => {
                g.run = [g.run[0].min(gap.run[0]), g.run[1].max(gap.run[1])];
                g.faces.extend(gap.faces);
            }
            None => gaps.push(gap),
        }
        false
    });
    let notches = doc
        .records
        .iter()
        .filter(|r| r.family == "rectangular_through_notches")
        .count();
    doc.records.extend(
        gaps.into_iter()
            .enumerate()
            .map(|(i, g)| g.record(notches + i)),
    );
}

/// The two walls, the floor and the body of the recess *r* refuses for its supports, if those
/// are all the faces it has.
fn refused(r: &Record) -> Option<([usize; 2], usize, Value)> {
    if r.record_type != "SectionRecessRefusal"
        || r.parameters.get("reason")?.as_str()? != "unsupported_support_geometry"
    {
        return None;
    }
    let faces = |name: &str| -> Option<Vec<usize>> {
        r.parameters
            .get("evidence")?
            .get(name)?
            .as_array()?
            .iter()
            .map(|f| f.as_u64().map(|f| f as usize))
            .collect()
    };
    let walls: [usize; 2] = faces("defining_faces")?.try_into().ok()?;
    let mut others = faces("constituent_faces")?;
    others.retain(|f| !walls.contains(f));
    let [floor] = others[..] else { return None };
    Some((walls, floor, r.parameters.get("body")?.clone()))
}
