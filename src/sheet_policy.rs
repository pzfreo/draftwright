//! Smallest-first automatic paper and sheet-count preferences.
use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::model::{self, Analysis, Invalid, Plan, Spec};
use crate::{layout, sheet_fit};

/// Cheap evidence for one paper/count request; `max` is a bound, not an allocation.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Candidate {
    pub size: String,
    /// Preferred largest paper, including for refused candidates.
    #[serde(default)]
    pub preferred_max_size: String,
    #[serde(default)]
    pub preferred_max_sheets: usize,
    pub max: usize,
    pub outcome: String,
    /// [`RULED_OUT`] when cheap reserved-footprint estimates proved the request cannot fit
    /// at any readable scale, so it was not planned; absent for planned candidates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scales: Vec<String>,
}

/// The [`Candidate::kind`] of a request ruled out before planning; its outcome starts
/// "ruled out: ".
pub const RULED_OUT: &str = "ruled_out";

// Layout/readability failures only: overlaps and crossings, ink outside its frame/bands,
// unreadable text/scale, and content left undrawn for space. Recognition and engineering
// findings do not choose paper. Compare code + sorted subjects against the automatic baseline
// so findings shared by every paper do not penalise a smaller sheet. Spatial codes count even
// at info severity; only the informational recovery summary is not a spatial/readability failure.
const FAILING_CODES: &[&str] = &[
    "annotation_overlap",
    "annotation_ink_overlap",
    "datum_symbol_overlap",
    "annotation_leader_crossing",
    "leader_on_extension",
    "leader_through_feature",
    "extension_through_feature",
    "annotation_off_sheet",
    "annotation_outside_area",
    "annotation_over_title_block",
    "annotation_over_view",
    "annotation_line_over_view",
    "title_field_overflow",
    "page_fit_uncertain",
    "views_do_not_fit",
    "views_overlap",
    "view_on_title_block",
    "turned_profile_superimposed",
    "turned_chain_no_clear_lane",
    "dimension_line_shared",
    "dimension_text_stray",
    "legibility_floor_breached",
    "layout_recovery_exhausted",
    "sheet_below_smallest_scale",
    "notes_not_placed",
    "table_not_placed",
    "table_dropped",
    "balloon_dropped",
    "callout_dropped",
    "location_ref_dropped",
    "off_axis_location_dropped",
    "section_dropped",
    "detail_unplaceable",
    "pmi_not_drawn",
    "view_plan_incomplete",
    "cross_reference_missing",
    "datum_not_identified",
];

/// Of those, and the profile angles, the ones that say something wanted is not on the drawing. An
/// automatic detail that finds no room is none: its dimensions stay on the parent view.
const LOST_CODES: &[&str] = &[
    "notes_not_placed",
    "table_not_placed",
    "table_dropped",
    "balloon_dropped",
    "callout_dropped",
    "location_ref_dropped",
    "off_axis_location_dropped",
    "section_dropped",
    "pmi_not_drawn",
    "view_plan_incomplete",
    "cross_reference_missing",
    "datum_not_identified",
    "angular_dimension_dropped",
];

/// What *plan* does not show: the losses it reports, its undrawn tolerances and datums, and what
/// *fuller* draws and it does not (measurements, sections and the author's details).
fn lost(plan: &Plan, fuller: &Plan) -> usize {
    let carried = model::carried(plan);
    let kept =
        |v: &&model::PlannedView| v.cut.is_some() || v.detail.as_ref().is_some_and(|d| d.authored);
    (plan.problems.iter())
        .filter(|p| LOST_CODES.contains(&p.code.as_str()))
        .count()
        + model::undrawn_gdt(plan)
        + model::carried(fuller).difference(&carried).count()
        + (fuller.views.iter().filter(kept))
            .filter(|v| !plan.views.iter().any(|w| w.id == v.id))
            .count()
}

fn problem_key(p: &model::Problem) -> (String, Vec<String>) {
    let mut subjects = p.subjects.clone();
    subjects.sort();
    subjects.dedup();
    (p.code.clone(), subjects)
}

pub(crate) fn layout_problem(problem: &model::Problem) -> bool {
    (FAILING_CODES.contains(&problem.code.as_str())
        || problem.labels().impact == crate::finding::Impact::Readability)
        && (problem.code != "layout_recovery_exhausted" || problem.severity != "info")
}

fn failures(analysis: &Analysis, plan: &Plan, floor: f64) -> BTreeSet<(String, Vec<String>)> {
    let mut failures: BTreeSet<_> = plan
        .problems
        .iter()
        .filter(|p| layout_problem(p))
        .map(problem_key)
        .collect();
    // This quality finding is measured from final ink, rather than emitted as a
    // Problem. Use the placer's corridor predicate, including its 1 mm clearance,
    // and compare code + item pair just like the reported crossing findings.
    for sheet in std::iter::once(&plan.sheet).chain(&plan.sheets) {
        let dimensions: Vec<_> = plan
            .dimensions
            .iter()
            .filter(|d| {
                plan.views
                    .iter()
                    .any(|v| v.id == d.view && v.sheet == sheet.number)
            })
            .cloned()
            .collect();
        failures.extend(
            crate::dims::leader_on_extension(&dimensions)
                .into_iter()
                .map(|subjects| ("leader_on_extension".into(), subjects)),
        );
    }
    failures.extend(crate::dims::sheet_route_limits(analysis, plan));
    // The outline box has no stroke width. At the frame its visible stroke is already
    // outside the drawing area. Use the renderer's line width, and the existing off-sheet
    // code/subject comparison; do not move or recover any candidate's geometry.
    let stroke = crate::output::layer_styles()[0].1.width;
    for (bounds, view) in sheet_fit::footprints(analysis, plan)
        .into_iter()
        .zip(&plan.views)
    {
        let page = plan
            .sheets
            .iter()
            .find(|s| s.number == view.sheet)
            .unwrap_or(&plan.sheet)
            .page;
        if bounds[0] < layout::margin() + stroke
            || bounds[1] < layout::margin() + stroke
            || bounds[2] > page[0] - layout::margin() - stroke
            || bounds[3] > page[1] - layout::margin() - stroke
        {
            failures.insert(("annotation_off_sheet".into(), vec![view.id.clone()]));
        }
    }
    // Internal automatic pairs suppress the explicit-scale warning, but must
    // still meet the automatic planner's existing printed-step minimum.
    if sheet_fit::illegible_steps(analysis, plan) > 0 {
        failures.insert(("legibility_floor_breached".into(), vec!["sheet".into()]));
    }
    if plan.sheet.scale_factor + 1e-9 < floor {
        failures.insert(("legibility_floor_breached".into(), vec!["sheet".into()]));
    }
    for view in plan.views.iter().filter(|v| v.id != "v:iso") {
        if view.scale + 1e-9 < floor {
            failures.insert(("legibility_floor_breached".into(), vec![view.id.clone()]));
        }
    }
    failures
}

/// Baseline outline sizes and reserved paper-mm bands. Outlines change with scale;
/// annotation lanes, captions and other furniture do not. Optional details and the
/// freely resized isometric are omitted, making the necessary fit test optimistic.
#[derive(Clone)]
struct Estimate {
    units: crate::units::Units,
    views: Vec<(String, [f64; 2], [f64; 2])>,
    /// Each block's sizes, in preference order: one for fixed furniture, one per block count
    /// for a hole table that may be split side by side ([`crate::hole_table::split_sizes`]).
    blocks: Vec<Vec<[f64; 2]>>,
    first_blocks: usize,
    scale: f64,
    aligned: bool,
}

impl Estimate {
    fn new(analysis: &Analysis, baseline: &Plan) -> Self {
        let outlines = sheet_fit::footprints(analysis, baseline);
        let bands = crate::view_gutters::bands(analysis, baseline);
        let views = baseline
            .views
            .iter()
            .zip(outlines)
            .zip(bands)
            .filter(|((v, _), _)| v.id != "v:iso" && v.detail.is_none())
            .map(|((v, outline), band)| {
                let size = [outline[2] - outline[0], outline[3] - outline[1]];
                let fixed = std::array::from_fn(|k| {
                    (outline[k] - band[k]).max(0.0) + (band[k + 2] - outline[k + 2]).max(0.0)
                });
                (v.id.clone(), size, fixed)
            })
            .collect();
        let size = |b: layout::Rect| vec![[b[2] - b[0], b[3] - b[1]]];
        let mut blocks: Vec<_> = baseline
            .notes_block
            .iter()
            .chain(&baseline.radius_notes_block)
            .map(|n| size(n.cells))
            .collect();
        blocks.extend(
            baseline
                .radius_table
                .iter()
                .filter(|t| t.table.placed.is_some())
                .map(|t| {
                    crate::tables::forms(
                        &t.table.rows,
                        crate::hole_table::columns(&baseline.spec, &t.table.id),
                    )
                }),
        );
        // R5 moves the rescue hole_table and declared tables, but general
        // notes, radius furniture and principal-view hole schedules stay on 1.
        // A hole table is judged in each form it may take, whole or split.
        let split = |t: &crate::hole_table::HoleTable| {
            (!t.blocks.is_empty() && t.blocks.iter().all(|b| b.placed.is_some()))
                .then(|| crate::hole_table::split_sizes(t, &baseline.spec))
        };
        blocks.extend(baseline.hole_tables.iter().filter_map(split));
        let first_blocks = blocks.len();
        blocks.extend(
            baseline
                .tables
                .iter()
                .filter(|t| t.placed.is_some())
                .map(|t| {
                    crate::tables::forms(&t.rows, crate::hole_table::columns(&baseline.spec, &t.id))
                }),
        );
        blocks.extend(baseline.hole_table.iter().filter_map(split));
        Self {
            units: baseline.sheet.units,
            views,
            first_blocks,
            blocks,
            scale: baseline.sheet.scale_factor,
            aligned: baseline.spec.views.values().all(|v| v.place.is_none()),
        }
    }

    fn compact_bound(&self, analysis: &Analysis, baseline: &Plan) -> Self {
        let outlines = sheet_fit::footprints(analysis, baseline);
        let mut estimate = self.clone();
        for (id, _, band) in &mut estimate.views {
            if let Some(i) = baseline.views.iter().position(|v| &v.id == id) {
                let saving = compact_savings(baseline, id, outlines[i]);
                for k in 0..2 {
                    band[k] = (band[k] - saving[k]).max(0.);
                }
            }
        }
        estimate
    }

    fn fits(&self, size: &str, max: usize, scale: f64) -> bool {
        self.shortfall(size, max, scale).is_none()
    }

    /// The first necessary condition `max` sheets of `size` paper fail at `scale`, stated
    /// with the reserved paper mm it needs against what the paper offers; `None` if all hold.
    fn shortfall(&self, size: &str, max: usize, scale: f64) -> Option<String> {
        // Invariant: Candidates select paper names from the fixed PAGES table.
        let (_, w, h) = crate::units::Paper::for_size(size)
            .pages()
            .iter()
            .find(|p| p.0 == size)
            .unwrap();
        let available = [w - 2.0 * layout::margin(), h - 2.0 * layout::margin()];
        let at = model::scale_name(scale);
        let frame = format!(
            "{size} drawable area is {:.0} × {:.0} mm",
            available[0], available[1]
        );
        let mut principal = std::collections::BTreeMap::new();
        let mut area = 0.0;
        let mut principal_area = 0.0;
        for (id, outline, band) in &self.views {
            let footprint =
                std::array::from_fn::<_, 2, _>(|k| outline[k] * scale / self.scale + band[k]);
            if (0..2).any(|k| footprint[k] > available[k]) {
                return Some(format!(
                    "{}{} needs at least {:.0} × {:.0} mm at {at}; {frame}",
                    crate::wording::view(id),
                    if band.iter().any(|b| *b > 0.0) {
                        " with its annotation bands"
                    } else {
                        ""
                    },
                    footprint[0],
                    footprint[1]
                ));
            }
            area += footprint[0] * footprint[1];
            if ["v:front", "v:plan", "v:side"].contains(&id.as_str()) {
                principal_area += footprint[0] * footprint[1];
                principal.insert(id.as_str(), footprint);
            }
        }
        // R5 keeps the aligned principal projections together on sheet 1.
        // With more sheets allowed it may move the plan to another sheet,
        // so only a single sheet must hold front and plan stacked.
        const GUTTER: f64 = 6.0;
        if self.aligned
            && let Some(front) = principal.get("v:front")
        {
            if let Some(side) = principal.get("v:side") {
                let across =
                    front[0] + side[0] + GUTTER - shared_band(&self.views, "v:front", "v:side", 0);
                if across > available[0] {
                    return Some(format!(
                        "aligned front and side views need at least {across:.0} mm across at {at}; {frame}"
                    ));
                }
            }
            if max == 1
                && let Some(plan) = principal.get("v:plan")
            {
                let high = front[1] + plan[1] + GUTTER;
                if high > available[1] {
                    return Some(format!(
                        "aligned front and plan views need at least {high:.0} mm high at {at}; {frame}"
                    ));
                }
            }
        }
        let mut first_area = 0.0;
        for (i, forms) in self.blocks.iter().enumerate() {
            // The fewest-block form that fits the drawable area, as the table is laid out;
            // the most split form when none does.
            let Some(&block) = forms
                .iter()
                .find(|b| (0..2).all(|k| b[k] <= available[k]))
                .or(forms.last())
            else {
                continue;
            };
            if i < self.first_blocks {
                first_area += block[0] * block[1];
            }
            if (0..2).any(|k| block[k] > available[k]) {
                return Some(format!(
                    "a table needs {:.0} × {:.0} mm; {frame}",
                    block[0], block[1]
                ));
            }
            // A tall block that cannot stack vertically with either aligned
            // principal must fit beside both, allowing their shared corridor.
            // R5 may move declared furniture, but not the principal schedules.
            if self.aligned
                && (max == 1 || i < self.first_blocks)
                && let (Some(front), Some(side)) =
                    (principal.get("v:front"), principal.get("v:side"))
                && block[1] + front[1] > available[1]
                && block[1] + side[1] > available[1]
            {
                let across = block[0] + front[0] + side[0]
                    - shared_band(&self.views, "v:front", "v:side", 0);
                if across > available[0] {
                    return Some(format!(
                        "a {:.0} mm tall table beside the aligned front and side views needs at least {across:.0} mm across at {at}; {frame}",
                        block[1]
                    ));
                }
            }
            area += block[0] * block[1];
        }
        let drawing_area = available[0] * available[1]
            - layout::title_block_width(*w) * crate::title_block::top([0.0; 4]);
        if principal_area + first_area > drawing_area {
            return Some(format!(
                "the principal views and sheet-1 tables need at least {:.0} mm² at {at}; one {size} sheet offers {drawing_area:.0} mm² beside the title block",
                principal_area + first_area
            ));
        }
        if area > drawing_area * max as f64 {
            return Some(format!(
                "views and tables need at least {area:.0} mm² at {at}; {max} {size} sheet(s) offer {:.0} mm² beside the title block",
                drawing_area * max as f64
            ));
        }
        None
    }

    /// Why no readable standard scale fits: the shortfall at the smallest readable scale,
    /// where every reserved outline is smallest, so every larger scale fails too.
    fn ruled_out(&self, size: &str, max: usize, floor: f64) -> String {
        let smallest = crate::units::scales(self.units)
            .iter()
            .copied()
            .rev()
            .find(|s| *s + 1e-9 >= floor);
        match smallest.and_then(|s| Some((s, self.shortfall(size, max, s)?))) {
            Some((s, shortfall)) => format!(
                "ruled out: {shortfall}; {} is the smallest readable scale",
                model::scale_name(s)
            ),
            None => format!(
                "ruled out: no standard scale reaches the readable floor {}",
                model::scale_name(floor)
            ),
        }
    }

    fn scale(&self, size: &str, max: usize, floor: f64) -> Option<f64> {
        crate::units::scales(self.units)
            .iter()
            .copied()
            .filter(|s| *s + 1e-9 >= floor)
            .find(|s| self.fits(size, max, *s))
    }
}

// Opposing annotation bands can share the common base corridor. Keep the
// remaining dimension tiers and callout widths in paper mm.
fn shared_band(views: &[(String, [f64; 2], [f64; 2])], a: &str, b: &str, k: usize) -> f64 {
    let band = |id| views.iter().find(|v| v.0 == id).map_or(0.0, |v| v.2[k]);
    band(a).min(band(b)).min(layout::dim_pad())
}

// With no detail owner, the baseline's printed primary steps must remain
// readable at the candidate's common scale. Do not tighten an inherited
// illegibility finding, or assume an authored/enlarged owner has sheet scale.
fn candidate_floor(analysis: &Analysis, baseline: &Plan, floor: f64) -> f64 {
    // Never newly compress a larger readable reference to the absolute 1:10
    // fallback just to retain preferred paper.
    let floor = if baseline.sheet.scale_factor > sheet_fit::absolute_floor(baseline.sheet.units) {
        floor.max(
            baseline
                .spec
                .scales()
                .iter()
                .copied()
                .rev()
                .find(|s| *s > sheet_fit::absolute_floor(baseline.sheet.units))
                .unwrap_or(sheet_fit::absolute_floor(baseline.sheet.units)),
        )
    } else {
        floor
    };
    if baseline.views.iter().any(|v| v.detail.is_some())
        || baseline.spec.views.values().any(|v| v.detail.is_some())
        || sheet_fit::illegible_steps(analysis, baseline) > 0
    {
        return floor;
    }
    let needed = sheet_fit::min_step_scale(analysis, baseline);
    let standard = baseline
        .spec
        .scales()
        .iter()
        .copied()
        .rev()
        .find(|s| *s >= needed)
        .unwrap_or(needed);
    floor.max(standard)
}

fn readable_floor(analysis: &Analysis, baseline: &Plan, spec: &Spec) -> f64 {
    // The unrestricted finished reference may already be just below a feature
    // target (e.g. a 3.96875 mm opening prints at 0.79375 mm at 1:5).
    // Do not turn that inherited clearance into a demand for the next standard
    // enlargement. Smaller candidates may not make it worse, and the author's
    // explicit smallest_scale remains a hard floor.
    candidate_floor(
        analysis,
        baseline,
        sheet_fit::min_geometry_scale_in(analysis, spec.units).min(baseline.sheet.scale_factor),
    )
    .max(crate::sheets::floor(spec).unwrap_or(0.))
}

fn cap(spec: &Spec) -> &str {
    spec.sheet
        .preferred_max_size
        .as_deref()
        .unwrap_or(spec.pages()[1].0)
}

fn preferred_sheets(spec: &Spec) -> usize {
    spec.sheet.preferred_max_sheets.unwrap_or(2) as usize
}

fn requests(spec: &Spec) -> Vec<(&'static str, usize)> {
    let preferred = spec
        .pages()
        .iter()
        .position(|p| p.0 == cap(spec))
        .unwrap_or(1);
    let hard = spec.sheets.as_ref().and_then(|s| s.max).unwrap_or(9).min(9) as usize;
    let count = preferred_sheets(spec).min(hard);
    let mut out: Vec<_> = spec.pages()[..=preferred]
        .iter()
        .map(|p| (p.0, 1))
        .collect();
    out.extend((2..=count).map(|n| (spec.pages()[preferred].0, n)));
    for p in &spec.pages()[preferred + 1..] {
        out.extend((1..=count).map(|n| (p.0, n)));
    }
    out.extend((count + 1..=hard).map(|n| (spec.pages()[4].0, n)));
    out
}

fn rank(plan: &Plan) -> (usize, usize, f64, usize) {
    let f = model::findings(plan);
    (
        f.hard,
        f.dropped + model::undrawn_gdt(plan),
        -plan.sheet.scale_factor,
        1 + plan.sheets.len(),
    )
}

// Ink that cannot be read whatever the reader's patience: overlapping text,
// leader-through-text, ink outside its frame, view area or title block, and
// furniture or views that could not be placed. Other layout warnings (extension,
// feature and hidden-edge crossings, route lengths) are reported but do not choose paper.
const UNREADABLE: &[&str] = &[
    "annotation_overlap",
    "annotation_ink_overlap",
    "datum_symbol_overlap",
    "leader_line_through_text",
    "leader_on_extension",
    "annotation_off_sheet",
    "annotation_outside_area",
    "annotation_over_title_block",
    "title_field_overflow",
    "page_fit_uncertain",
    "views_do_not_fit",
    "views_overlap",
    "view_on_title_block",
    "notes_not_placed",
    "table_not_placed",
];

/// Usable relative to the automatic baseline: never clipped and never below the readable
/// floor; otherwise disqualified only by unreadable, error or loss findings (code + subjects,
/// printed-step breaches, drops) that the automatic baseline does not have. Warnings the
/// baseline shares never make a crowded-but-readable drawing lose to an enlargement.
/// `Err` names the check that refused the candidate, for the sheet-choice basis.
fn actual_space_drops(plan: &Plan) -> usize {
    plan.problems
        .iter()
        .filter(|p| crate::hole_table::DROPS.contains(&p.code.as_str()))
        .count()
}

fn finished_preview(
    analysis: &Analysis,
    spec: &Spec,
    intent: &Spec,
    plan: &Plan,
    reference: Option<&Plan>,
) -> Result<Plan, Invalid> {
    crate::planning::isolated(analysis, || {
        let mut preview = plan.clone();
        preview.spec = intent.clone();
        let mut preview = model::finish_presentation(analysis, spec, preview)?;
        crate::dims::contacts::report(analysis, &mut preview);
        if let Some(reference) = reference {
            let fixed_contacts = crate::dims::contacts::fixed_stroke_contacts(&preview);
            let reference_fixed = crate::dims::contacts::fixed_stroke_contacts(reference);
            let note_contacts = crate::dims::contacts::note_line_contacts(&preview);
            let reference_notes = crate::dims::contacts::note_line_contacts(reference);
            let ids = preview
                .problems
                .iter()
                .chain(&fixed_contacts)
                .filter(|p| {
                    matches!(
                        p.code.as_str(),
                        "leader_along_centreline"
                            | "leader_through_feature"
                            | "leader_centerline_overlap"
                            | "annotation_leader_crossing"
                            | "leader_across_view"
                            | "label_crowded"
                    ) && !reference
                        .problems
                        .iter()
                        .chain(&reference_fixed)
                        .any(|r| problem_key(r) == problem_key(p))
                })
                .flat_map(|p| {
                    p.subjects
                        .iter()
                        .filter(|s| {
                            preview.dimensions.iter().any(|d| &d.id == *s)
                                || preview.gdt.iter().any(|g| &g.id == *s)
                        })
                        .cloned()
                })
                .chain(
                    note_contacts
                        .iter()
                        .filter(|p| !reference_notes.contains(p))
                        .flat_map(|(_, ids)| ids.iter().cloned()),
                )
                .collect::<BTreeSet<_>>();
            if !ids.is_empty() {
                crate::dims::callout_routes::finish_new_contacts(
                    analysis,
                    spec,
                    &mut preview,
                    &ids,
                    reference,
                );
            }
        }
        if let Some(reference) = reference {
            model::finish_selected(analysis, &mut preview);
            crate::dims::contacts::clear_new_section_contacts(&mut preview, reference);
            crate::dims::contacts::report(analysis, &mut preview);
        }
        // A settled callout can leave the estimate's band even though its ink
        // fits the paper (GRM-04's archived recognition). Reuse whole-block
        // packing after routing, keeping every witness and leader unchanged.
        if !crate::nominal::comparison()
            && model::findings(&preview).clean()
            && preview
                .problems
                .iter()
                .any(|p| p.code == "annotation_outside_area")
            && let Some(mut packed) = sheet_fit::pack_gdt(analysis, &preview, &preview)
        {
            model::finish_selected(analysis, &mut packed);
            if crate::dims::callout_routes::no_regression(&preview.problems, &packed.problems) {
                preview = packed;
            }
        }
        Ok(preview)
    })
}

fn crowded_labels(plan: &Plan) -> usize {
    crate::dims::crowded_labels(plan)
}

/// Bounds below the actual base can be rejected before lowering any glyphs.
/// Enlarged detail owners keep their own scale and are checked on the trial.
fn reduction_floor(analysis: &Analysis, base: &Plan) -> f64 {
    let mut needed: f64 = 0.;
    for d in base
        .dimensions
        .iter()
        .filter(|d| d.placed.is_some() || matches!(d.state, crate::items::State::Covered { .. }))
    {
        let Some(view) = base
            .views
            .iter()
            .find(|v| v.id == d.view && v.detail.is_none())
        else {
            continue;
        };
        for m in &d.measurements {
            let Some(f) = analysis.features.iter().find(|f| f.id == m.feature) else {
                continue;
            };
            let key = match f.kind.as_str() {
                "hole" | "boss" | "cylindrical_profile" => "diameter",
                "slot" => "width",
                _ => continue,
            };
            if let Some(size) = f
                .parameters
                .get(key)
                .and_then(|v| v.as_f64())
                .filter(|v| v.is_finite() && *v > 0.)
            {
                needed = needed.max(base.sheet.scale_factor * 1.5 / (size * view.scale));
            }
        }
    }
    needed.min(base.sheet.scale_factor)
}

/// Reductions must retain readable dimensioned openings, even when they inherit
/// the reference's contact codes. Edge radii/chamfers are stated by callouts.
fn minimum_reduction_opening(analysis: &Analysis, plan: &Plan, base: &Plan) -> Result<(), String> {
    if plan.sheet.scale_factor + 1e-9 >= base.sheet.scale_factor {
        return Ok(());
    }
    const MINIMUM: f64 = 1.5;
    for d in plan
        .dimensions
        .iter()
        .filter(|d| d.placed.is_some() || matches!(d.state, crate::items::State::Covered { .. }))
    {
        let scale = plan
            .views
            .iter()
            .find(|v| v.id == d.view)
            .map_or(plan.sheet.scale_factor, |v| v.scale);
        for m in &d.measurements {
            let Some(f) = analysis.features.iter().find(|f| f.id == m.feature) else {
                continue;
            };
            let key = match f.kind.as_str() {
                "hole" | "boss" | "cylindrical_profile" => "diameter",
                "slot" => "width",
                _ => continue,
            };
            if let Some(size) = f
                .parameters
                .get(key)
                .and_then(|v| v.as_f64())
                .filter(|v| v.is_finite() && *v > 0.)
                && size * scale + 1e-6 < MINIMUM
            {
                return Err(format!(
                    "reduction refused: dimensioned {} {} is {:.3} paper mm, below {MINIMUM:.1} mm",
                    f.kind,
                    f.id,
                    size * scale
                ));
            }
        }
    }
    Ok(())
}

/// A smaller scale on smaller paper replaces *base* only where the fill rule prefers it
/// (docs/h6-sheet-policy.md, rule 5).
fn reduction_fills(analysis: &Analysis, plan: &Plan, base: &Plan) -> Result<(), String> {
    let one_sheet = plan.sheets.is_empty() && base.sheets.is_empty();
    if !one_sheet || plan.sheet.scale_factor + 1e-9 >= base.sheet.scale_factor {
        return Ok(());
    }
    let key = |p: &Plan| {
        let fill = sheet_fit::selection_fill(analysis, p, true);
        (p.sheet.scale_factor, p.sheet.page[0], fill)
    };
    let (new, old) = (key(plan), key(base));
    if sheet_fit::rank(old, new).is_lt() {
        return Err(format!(
            "reduction refused: it fills {:.1}% of {}, and {} at {} fills {:.1}%",
            new.2 * 100.0,
            plan.sheet.size,
            base.sheet.size,
            base.sheet.scale,
            old.2 * 100.0
        ));
    }
    Ok(())
}

fn reduction_readable(analysis: &Analysis, plan: &Plan, base: &Plan) -> Result<(), String> {
    minimum_reduction_opening(analysis, plan, base)?;
    if plan.sheet.scale_factor + 1e-9 < base.sheet.scale_factor
        && crate::dims::converging_terminations(analysis, plan)
    {
        return Err("reduction refused: at least two annotations terminate within 1 mm of a feature smaller than 8 paper mm".into());
    }
    Ok(())
}

fn isolated_contacts_readable(
    analysis: &Analysis,
    plan: &Plan,
    displaced: &Plan,
) -> Result<(), String> {
    let (before, after) = (crowded_labels(displaced), crowded_labels(plan));
    if after > before {
        Err(format!(
            "cosmetic exception refused: label_crowded increases {before} to {after}"
        ))
    } else if crate::dims::converging_terminations(analysis, plan) {
        Err("cosmetic exception refused: at least two annotations terminate within 1 mm of a feature smaller than 8 paper mm".into())
    } else {
        Ok(())
    }
}

/// Whether *plan* draws the part at a larger scale than *reference*.
fn enlarges(plan: &Plan, reference: &Plan) -> bool {
    plan.sheet.scale_factor > reference.sheet.scale_factor + 1e-9
}

/// A callout's leader grown too far on *plan* beside *before*. Where the part is drawn larger
/// its leaders lengthen with it, and only one that roughly doubles refuses
/// ([`model::longer_callouts`]). At the same scale or a smaller one nothing is drawn larger to
/// lengthen a leader, so growth there is the tighter sheet pushing the callout away, and the
/// 2 mm rule stands ([`model::lengthened_callouts`]; GRM-04's A4 at its A3's 5:1 sends
/// ⌀2.4 THRU 22 mm past its view's area).
fn grown_callouts(plan: &Plan, before: &Plan) -> bool {
    model::grown_callouts(plan, before)
}

fn usable(analysis: &Analysis, plan: &Plan, reference: &Plan, floor: f64) -> Result<(), String> {
    usable_with_base_contacts(analysis, plan, reference, floor, None, false)
}

fn usable_with_base_contacts(
    analysis: &Analysis,
    plan: &Plan,
    reference: &Plan,
    floor: f64,
    base_contacts: Option<&Plan>,
    strict_routes: bool,
) -> Result<(), String> {
    usable_prepared(
        analysis,
        plan,
        reference,
        floor,
        base_contacts,
        strict_routes,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn usable_prepared(
    analysis: &Analysis,
    plan: &Plan,
    reference: &Plan,
    floor: f64,
    base_contacts: Option<&Plan>,
    strict_routes: bool,
    prepared_reference: Option<&BTreeSet<(String, Vec<String>)>>,
    unbroken_routes: Option<&Plan>,
) -> Result<(), String> {
    let drops = |p: &Plan| {
        p.problems
            .iter()
            .filter(|q| crate::hole_table::DROPS.contains(&q.code.as_str()))
            .map(problem_key)
            .collect::<BTreeSet<_>>()
    };
    let refusal = if !sheet_fit::inside_frames(analysis, plan) {
        Some("ink leaves the drawable frame")
    } else if plan.sheet.scale_factor + 1e-9 < floor
        || plan
            .views
            .iter()
            .any(|v| v.id != "v:iso" && v.scale + 1e-9 < floor)
    {
        Some("below the readable scale")
    } else if sheet_fit::illegible_steps(analysis, plan)
        > sheet_fit::illegible_steps(analysis, reference)
    {
        Some("more illegible steps")
    } else if !crate::nominal::comparison()
        && model::angular_losses(plan) > model::angular_losses(reference)
    {
        Some("required profile angles not carried")
    } else if !model::carries_required(reference, plan) {
        Some("required items not carried")
    } else if !drops(plan).is_subset(&drops(reference)) {
        Some("new dropped items")
    } else if model::undrawn_gdt(plan) > model::undrawn_gdt(reference) {
        Some("more undrawn GD&T")
    } else if !unreported_losses(plan).is_subset(&unreported_losses(reference)) {
        Some("unreported lost dimensions")
    } else if strict_routes
        && grown_callouts(plan, reference)
        && unbroken_routes.is_none_or(|p| grown_callouts(plan, p))
    {
        Some(if enlarges(plan, reference) {
            "a callout's leader doubles beyond the displaced drawing"
        } else {
            "a callout grows more than 2 paper mm beyond the displaced drawing"
        })
    } else if pictorial_only_sheet(&plan.spec, plan) {
        Some("a sheet carries only the pictorial view")
    } else {
        None
    };
    if let Some(reason) = refusal {
        return Err(reason.into());
    }
    let mut inherited = prepared_reference
        .cloned()
        .unwrap_or_else(|| failures(analysis, reference, floor));
    inherited.extend(reference.problems.iter().map(problem_key));
    if let Some(base) = base_contacts {
        inherited.extend(
            failures(analysis, base, floor)
                .into_iter()
                .filter(|(code, _)| code == "leader_on_extension"),
        );
        inherited.extend(
            base.problems
                .iter()
                .filter(|p| p.code == "leader_on_extension")
                .map(problem_key),
        );
    }
    let unreadable = |code: &str, severity: &str| {
        (severity == "error" && FAILING_CODES.contains(&code))
            || (severity != "info" && UNREADABLE.contains(&code))
    };
    // The inner pass retains the established recovery policy. The preferred-scale
    // pass must clear every added warning against that actual published base.
    let reported = plan
        .problems
        .iter()
        .filter(|p| unreadable(&p.code, &p.severity) || (strict_routes && p.severity == "warning"))
        .map(problem_key);
    // Measured from final ink rather than reported: a leader on an extension line reads as
    // that line. Leader runs beside model ink, hidden-edge crossings and route lengths are
    // reported route quality and stay advisory.
    // A split costs the reader a page turn, so it must not also add route defects: on more
    // than one sheet, new leader runs beside model ink and hidden-edge crossings refuse it.
    let split = !plan.sheets.is_empty();
    let mut measured: Vec<_> = failures(analysis, plan, floor)
        .into_iter()
        .filter(|(code, _)| {
            code == "leader_on_extension"
                || code == "annotation_off_sheet"
                || ((split || strict_routes)
                    && (code == "leader_ink_run" || code == "leader_hidden_crossing"))
        })
        .collect();
    if strict_routes {
        measured.extend(
            crate::dims::contacts::fixed_stroke_contacts(plan)
                .iter()
                .map(problem_key),
        );
        inherited.extend(
            crate::dims::contacts::fixed_stroke_contacts(reference)
                .iter()
                .map(problem_key),
        );
    }
    // A dimension line against a callout's text is in no report. A larger scale must not
    // add one (10047 and 10063 at 2:1 each ran one beside a slot or bore note).
    if strict_routes && enlarges(plan, reference) {
        measured.extend(crate::dims::contacts::note_line_contacts(plan));
        inherited.extend(crate::dims::contacts::note_line_contacts(reference));
    }
    measured.extend(frame_conflicts(plan));
    inherited.extend(frame_conflicts(reference));
    let new: BTreeSet<_> = reported
        .chain(measured)
        .filter(|key| !inherited.contains(key))
        .map(|(code, _)| code)
        .collect();
    if new.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "unreadable ink, required losses or unreadable scale: new {}",
            new.into_iter().collect::<Vec<_>>().join(", ")
        ))
    }
}

/// View frames (with their annotation bands) on the title block or on each other, page by
/// page, as the quality audit measures them.
fn frame_conflicts(plan: &Plan) -> Vec<(String, Vec<String>)> {
    let overlap =
        |a: [f64; 4], b: [f64; 4]| a[0] < b[2] && a[2] > b[0] && a[1] < b[3] && a[3] > b[1];
    let mut out = Vec::new();
    for sheet in std::iter::once(&plan.sheet).chain(&plan.sheets) {
        let views: Vec<_> = plan
            .views
            .iter()
            .filter(|v| v.sheet == sheet.number)
            .collect();
        for (i, v) in views.iter().enumerate() {
            if overlap(v.area, sheet.title_block) {
                out.push(("view_on_title_block".into(), vec![v.id.clone()]));
            }
            for w in &views[i + 1..] {
                if overlap(v.area, w.area) {
                    out.push(("views_overlap".into(), vec![v.id.clone(), w.id.clone()]));
                }
            }
        }
    }
    out
}

/// Distinguish clipped annotation ink from a view outline that already leaves
/// the frame. Only the former warrants an annotation-scale advisory.
fn frame_refusal(analysis: &Analysis, plan: &Plan) -> &'static str {
    // Match inside_frames' outline stroke and tolerance exactly.
    let gutter = layout::margin() + crate::output::layer_styles()[0].1.width / 2.0 - 1e-6;
    let geometry_fits = sheet_fit::footprints(analysis, plan)
        .into_iter()
        .take(plan.views.len())
        .zip(&plan.views)
        .all(|(b, view)| {
            let page = plan
                .sheets
                .iter()
                .find(|s| s.number == view.sheet)
                .unwrap_or(&plan.sheet)
                .page;
            b[0] >= gutter && b[1] >= gutter && b[2] <= page[0] - gutter && b[3] <= page[1] - gutter
        });
    if geometry_fits {
        "annotation ink leaves the drawable frame"
    } else {
        "view geometry leaves the drawable frame"
    }
}

// A sheet that carries only the freely fitted isometric is not a meaningful split: the
// orientation view belongs beside the views it explains, shrunk if need be, or beside a
// table that went to another sheet. An author's own sheet assignment for the isometric
// (in `spec`) is kept.
pub(crate) fn pictorial_only_sheet(spec: &Spec, plan: &Plan) -> bool {
    let authored = spec.views.get("iso").is_some_and(|v| v.sheet.is_some());
    !authored
        && plan.sheets.iter().any(|sheet| {
            let mut on = plan
                .views
                .iter()
                .filter(|v| v.sheet == sheet.number)
                .peekable();
            let tabled = plan
                .hole_table
                .iter()
                .chain(&plan.hole_tables)
                .any(|t| t.sheet == sheet.number)
                || plan.tables.iter().any(|t| t.sheet == sheet.number);
            on.peek().is_some() && !tabled && on.all(|v| v.id == "v:iso")
        })
}

// A dimension that could not be drawn must be stated by a problem naming it.
fn unreported_losses(plan: &Plan) -> BTreeSet<&str> {
    plan.dimensions
        .iter()
        .filter(|d| {
            matches!(&d.state, crate::items::State::NotDrawable { reason_code }
                if !plan.problems.iter().any(|q| q.code == *reason_code && q.subjects.contains(&d.id)))
        })
        .map(|d| d.id.as_str())
        .collect()
}

// The planner's internal first-estimate trace is not a replan the author asked for:
// `layout_replanned` belongs to kept layouts and local fixes ([`crate::local_layout`]).
fn drop_internal_replan(plan: &mut Plan) {
    plan.problems.retain(|p| p.id != "p:layout_replanned:sheet");
}

fn finish_choice(mut plan: Plan, spec: &Spec, candidates: Vec<Candidate>, reason: &str) -> Plan {
    plan.spec = spec.clone();
    plan.problems
        .retain(|p| p.id != "p:sheet_preference_exceeded:sheet");
    // Forced pairs, including explicit-layout replays and compact trials, are
    // search candidates. Their sheet/scale was not authored in the original Spec.
    if automatic(spec) {
        plan.sheet.basis = plan
            .sheet
            .basis
            .replace("as the spec asks", "from the automatic paper/scale search");
    }
    drop_internal_replan(&mut plan);
    plan.sheet.default = true;
    for s in &mut plan.sheets {
        s.default = true;
    }
    let larger = spec.pages().iter().position(|p| p.0 == plan.sheet.size)
        > spec.pages().iter().position(|p| p.0 == cap(spec));
    let more = 1 + plan.sheets.len() > preferred_sheets(spec);
    if larger || more {
        let which = match (larger, more) {
            (true, true) => "paper size and sheet count",
            (true, false) => "paper size",
            _ => "sheet count",
        };
        plan.problems.push(model::Problem {
            id: "p:sheet_preference_exceeded:sheet".into(),
            code: "sheet_preference_exceeded".into(), severity: "info".into(),
            message: format!("Preferred {which} exceeded: using {} sheet(s) of {} at {}. No layout within preferred {} paper and {} sheet(s) kept all ink inside the frame at a readable scale without unreadable ink or required losses.",
                1+plan.sheets.len(),plan.sheet.size,plan.sheet.scale,cap(spec),preferred_sheets(spec)),
            subjects: vec!["sheet".into()], ..Default::default()
        });
    }
    plan.status = crate::completeness::status(&plan.problems);
    explain(&mut plan, candidates, reason);
    plan
}

/// A usable preference candidate does not clear a shortfall the automatic search found: when
/// no standard sheet had a legible scale and the candidate is still below the opening
/// legibility floor, it says so, as the baseline did.
fn illegible_shortfall(analysis: &Analysis, spec: &Spec, baseline: &Plan, plan: &mut Plan) {
    let legible = sheet_fit::min_legible_scale_in(analysis, spec.units)
        .max(crate::sheets::floor(spec).unwrap_or(0.));
    let exhausted = |p: &Plan| {
        p.problems
            .iter()
            .any(|q| q.code == "layout_recovery_exhausted" && q.severity == "warning")
    };
    if !exhausted(baseline) || exhausted(plan) || plan.sheet.scale_factor + 1e-9 >= legible {
        return;
    }
    plan.problems.push(model::Problem {
        id: "p:layout_recovery_exhausted:sheet".into(),
        code: "layout_recovery_exhausted".into(),
        severity: "warning".into(),
        message: format!(
            "{} at {} is below {}, the opening legibility floor; no standard sheet and legible scale yields a valid complete drawing, so this usable drawing and its findings are kept.",
            plan.sheet.size,
            plan.sheet.scale,
            model::scale_name(legible)
        ),
        subjects: vec!["sheet".into()],
        ..Default::default()
    });
    plan.status = crate::completeness::status(&plan.problems);
}

/// [`select_once`], with an idle view left out (#222) only when that keeps the drawing on
/// paper no larger than the drawing with it shown takes at its first choice: otherwise, when
/// keeping the view reaches smaller paper, the view is kept. The plan keeps the caller's spec,
/// so planning it again reaches the same drawing.
pub(crate) fn select(analysis: &Analysis, spec: &Spec) -> Result<Plan, Invalid> {
    if spec.units.is_auto() {
        return crate::units::with_declared_default(analysis, spec, select);
    }
    crate::sheets::check_max(spec)?;
    // Pin replays derive the same canonical paper inputs for annotation-only edits.
    // Retain that exact selection in session preparation instead of searching again.
    let key = serde_json::to_vec(&(spec, crate::planning::policy_key(analysis)))
        .expect("sheet selection inputs serialize");
    crate::planning::memo(analysis, "selected-paper", key, || {
        if !spec.views.sections.is_empty() {
            return select_requested(analysis, spec);
        }
        let plan = select_uncached(analysis, spec)?;
        if (spec.sheet.size.is_none() || spec.sheet.scale.is_none())
            && let Some(unbroken) = crate::broken::without(spec)
        {
            let mut full = select(analysis, &unbroken)?;
            let rank = |p: &Plan| spec.pages().iter().position(|g| g.0 == p.sheet.size);
            if rank(&plan) > rank(&full) || plan.sheet.scale_factor + 1e-9 < full.sheet.scale_factor
            {
                full.spec = spec.clone();
                for (name, _) in spec.views.iter().filter(|(_, v)| v.broken.is_some()) {
                    crate::broken::not_applied(
                        &mut full.problems,
                        name,
                        &format!("views/{name}/break"),
                        "no clean broken arrangement preserves the unbroken paper and scale; automatic policy keeps the unbroken drawing; pin sheet/size and sheet/scale to choose another pair",
                    );
                }
                return Ok(full);
            }
        }
        Ok(plan)
    })
}

/// What adding requested cuts cost the drawing that it had: an extra sheet, a hole table or a
/// caption or required items. Where a cutting-plane line crosses labels is not counted: more
/// paper at the same scale does not change it, so it stays a finding.
fn cost(plan: &Plan, base: &Plan) -> Option<String> {
    if plan.sheets.len() > base.sheets.len() {
        return Some("an extra sheet".into());
    }
    if plan.hole_tables.len() < base.hole_tables.len() {
        return Some("its hole table".into());
    }
    // Larger paper takes the isometric as large as it likes; on the same paper the cuts must not
    // shrink it (and so lose its scale caption).
    let iso = |p: &Plan| p.views.iter().find(|v| v.id == "v:iso").map(|v| v.scale);
    if plan.sheet.size == base.sheet.size
        && iso(plan).zip(iso(base)).is_some_and(|(a, b)| a < b - 1e-9)
    {
        return Some("a caption".into());
    }
    (model::findings(plan).dropped > model::findings(base).dropped).then(|| "required items".into())
}

/// Requested sections keep the paper and scale the drawing has without them (the caller's
/// `sheet/size` and `sheet/scale` still win) and take the free room the packer finds. When they
/// do not fit, the next larger paper is tried at the same scale; on the largest, or on fixed
/// paper, the last request is left out, with a finding.
fn select_requested(analysis: &Analysis, spec: &Spec) -> Result<Plan, Invalid> {
    let mut refusals = Vec::new();
    let drawable: Vec<usize> = crate::sections::resolve(analysis, spec, &mut refusals)?
        .into_iter()
        .map(|(i, _)| i)
        .collect();
    let mut bare = spec.clone();
    bare.views.sections.clear();
    for name in spec.views.sections.iter().filter_map(|r| r.view_name()) {
        bare.views.remove(name);
    }
    let base = select(analysis, &bare)?;
    let pages = spec.pages();
    let sizes: Vec<&str> = if spec.sheet.size.is_some() {
        vec![base.sheet.size.as_str()]
    } else {
        let first = pages.iter().position(|p| p.0 == base.sheet.size);
        pages[first.unwrap_or(0)..].iter().map(|p| p.0).collect()
    };
    let mut costly: Option<(String, String)> = None;
    // Leave out the last drawable request, then the one before it, until the rest fit.
    for kept in (0..=drawable.len()).rev() {
        let keep = drawable
            .get(kept)
            .copied()
            .unwrap_or(spec.views.sections.len());
        for size in &sizes {
            let mut forced = spec.clone();
            forced.views.sections.truncate(keep);
            forced.sheet.size = Some((*size).into());
            forced.sheet.scale = Some(base.sheet.scale.clone());
            // The drawing without the requests has these sheets and this spacing; keep them.
            forced.sheets.get_or_insert_with(Default::default).max =
                Some(1 + base.sheets.len() as u32);
            if forced.sheet.dimension_spacing.is_none() {
                forced.sheet.dimension_spacing = Some(base.sheet.dimension_spacing);
            }
            // With every request left out the drawing is the one without them, as selected.
            let mut plan = if kept == 0 {
                let mut plan = base.clone();
                // Requests refused before the first one that was left out are still said.
                plan.problems.extend(
                    refusals
                        .iter()
                        .filter(|p| {
                            p.id.rsplit('/')
                                .next()
                                .and_then(|i| i.parse::<usize>().ok())
                                .is_some_and(|i| i < keep)
                        })
                        .cloned(),
                );
                plan
            } else {
                let plan = select_uncached(analysis, &forced)?;
                if crate::sections::unplaced(&plan) {
                    continue;
                }
                let mut plan = model::finish_presentation(analysis, &forced, plan)?;
                model::finish_selected(analysis, &mut plan);
                if let Some(what) = cost(&plan, &base) {
                    costly = Some((size.to_string(), what));
                    continue;
                }
                plan
            };
            plan.spec.sheet.size = spec.sheet.size.clone();
            plan.spec.sheet.scale = spec.sheet.scale.clone();
            plan.spec.views.sections = spec.views.sections.clone();
            plan.sheet.default = base.sheet.default;
            plan.sheet.basis = format!(
                "{} at {} is the paper and scale the drawing has without the requested sections; {}",
                base.sheet.size, base.sheet.scale, plan.sheet.basis
            );
            for (i, r) in spec.views.sections.iter().enumerate().skip(keep) {
                let reason = if drawable.contains(&i) {
                    let paper = if spec.sheet.size.is_some() {
                        "the paper the spec fixes"
                    } else {
                        "the largest paper"
                    };
                    match &costly {
                        Some((size, what)) => format!(
                            "on {size} at {}, {paper}, it costs the drawing {what} that it has without the request",
                            base.sheet.scale
                        ),
                        None => format!(
                            "it does not fit {} at {}, {paper}",
                            sizes.last().copied().unwrap_or_default(),
                            base.sheet.scale
                        ),
                    }
                } else if let Some(p) = refusals.iter().find(|p| p.id.ends_with(&format!("/{i}"))) {
                    plan.problems.push(p.clone());
                    continue;
                } else {
                    continue;
                };
                plan.problems.push(model::Problem {
                    id: format!("p:section_not_shown:sections/{i}"),
                    code: "section_not_shown".into(),
                    severity: "warning".into(),
                    message: format!(
                        "Rejected views/sections/{i}: section {} through {} is retained but not drawn: {reason}.",
                        r.id, r.through
                    ),
                    subjects: vec![r.through.clone()],
                    fix: if spec.sheet.size.is_some() {
                        vec![crate::items::Op::remove("sheet/size")]
                    } else {
                        Vec::new()
                    },
                    ..Default::default()
                });
            }
            plan.status = crate::completeness::status(&plan.problems);
            return Ok(plan);
        }
    }
    unreachable!("the drawing without the requested sections always fits its own pair")
}

fn select_uncached(analysis: &Analysis, spec: &Spec) -> Result<Plan, Invalid> {
    crate::dims::idle_decided(analysis, spec, || {
        let plan = select_once(analysis, spec)?;
        let decision = crate::dims::idle_decision(analysis, spec);
        let paper = |p: &Plan| {
            (
                spec.pages()
                    .iter()
                    .position(|g| g.0 == p.sheet.size)
                    .unwrap_or(usize::MAX),
                1 + p.sheets.len(),
            )
        };
        let (Some(v), Some(shown)) = (decision.dropped, decision.paper) else {
            return Ok(plan);
        };
        let escalated = |p: &Plan| {
            let (page, count) = paper(p);
            page > shown.0 || count > shown.1
        };
        if !automatic(spec)
            || plan.views.iter().any(|w| w.id == format!("v:{v}"))
            || !escalated(&plan)
        {
            return Ok(plan);
        }
        let mut named = spec.clone();
        named.views.insert(v.into(), Default::default());
        match crate::dims::with_idle_view(None, || select_once(analysis, &named)) {
            Ok(mut kept) if paper(&kept) < paper(&plan) => {
                kept.spec = plan.spec.clone();
                kept.sheet.basis += &format!(
                    "; the {v} view, which no dimension needs, is kept: leaving it out took {} at {}",
                    plan.sheet.size, plan.sheet.scale
                );
                Ok(kept)
            }
            _ => Ok(plan),
        }
    })
}

fn select_once(analysis: &Analysis, spec: &Spec) -> Result<Plan, Invalid> {
    // Historical, unrendered routing templates retain their established scale.
    // Only the live drawing makes the new paper/scale choice.
    select_scales(
        analysis,
        spec,
        !crate::nominal::comparison(),
        &mut Default::default(),
    )
}

#[derive(Default)]
struct ForcedTrials {
    // One selection has one authored intent. Optional automatic detail recipes
    // belong to the presentation being judged, not to a new author request.
    plans: std::collections::BTreeMap<(String, u64, bool, usize), Result<Plan, Invalid>>,
    /// The same trials planned once more with the height ladder at lane pitch
    /// ([`crate::planning::lane_ladder`]); `None` where that drawing lacks room too.
    lane_plans: std::collections::BTreeMap<(String, u64, bool, usize), Option<Plan>>,
    estimate: Option<Estimate>,
    compact_estimate: Option<Estimate>,
}

fn select_scales(
    analysis: &Analysis,
    spec: &Spec,
    maximise: bool,
    forced_trials: &mut ForcedTrials,
) -> Result<Plan, Invalid> {
    if automatic(spec) && crate::placement_intent::has_pins(spec) {
        let retained = pinned(analysis, spec)?;
        let requested_cut = !spec.views.sections.is_empty()
            || spec.views.get(model::SECTION).is_some_and(|v| !v.omit);
        if !requested_cut || model::finished_sheets_fit(analysis, &retained) {
            return Ok(retained);
        }
        // Adding a cut changes the canonical composition. A pin in that new
        // composition must participate in paper trials if its ink no longer fits;
        // retaining an automatic pair must not publish clipped ink.
        let mut selected = select_scales_full(analysis, spec, maximise, forced_trials)?;
        selected.sheet.basis +=
            "; requested section and pinned ink require a new fitting canonical paper/scale pair";
        return Ok(selected);
    }
    if automatic(spec)
        && !crate::nominal::comparison()
        && let Some(base) = tolerance_reference(spec)
    {
        let canonical = select(analysis, &base)?;
        let compact = canonical.sheet.dimension_spacing == model::DimensionSpacing::Compact;
        let reused = crate::dims::with_compact(compact, || {
            let plan = replay_pins(analysis, spec, &base, canonical.clone())?;
            let mut plan = model::finish_presentation(analysis, spec, plan)?;
            model::finish_selected(analysis, &mut plan);
            Ok::<_, Invalid>(plan)
        });
        let refused = match reused {
            Ok(plan) => {
                let warnings = new_tolerance_warnings(analysis, &plan, &canonical);
                if warnings.is_empty() {
                    return Ok(plan);
                }
                warnings.into_iter().collect::<Vec<_>>().join(", ")
            }
            Err(error) => error.message,
        };
        // The tolerance is part of the full request. Bypass only this shortcut,
        // including in the inner recovery pass, rather than stripping its ink.
        let mut selected = select_scales_full(analysis, spec, maximise, forced_trials)?;
        // Match replay's migrated authored intent rather than publishing a
        // forced trial's automatically generated source binding.
        let migrated = model::migrate(spec, analysis)?;
        selected.spec =
            crate::recognition_corrections::canonical(analysis, &migrated)?.into_owned();
        selected.sheet.basis += &format!(
            "; tolerance-only retained frame refused: {refused}; full paper/scale selection used"
        );
        return Ok(selected);
    }
    select_scales_full(analysis, spec, maximise, forced_trials)
}

fn select_scales_full(
    analysis: &Analysis,
    spec: &Spec,
    maximise: bool,
    forced_trials: &mut ForcedTrials,
) -> Result<Plan, Invalid> {
    let (selected, rows) = crate::planning::watch_rows(|| {
        select_scales_widths(analysis, spec, maximise, forced_trials)
    });
    let selected = selected?;
    // A GD&T frame or a step-height ladder standing beside its view widens the view's block,
    // which can cost the drawing its paper or scale (#586). Where a single-sheet repack onto
    // smaller paper refused an arrangement that could fit without control frames and step-height
    // ladders, select again with them charged for that width. The narrowed drawing is kept only
    // where its narrower blocks decide the sheet: they win smaller paper or a larger scale. A
    // drawing whose sheet no width decides is unchanged.
    let page = |size: &str| spec.pages().iter().position(|q| q.0 == size);
    let smaller = |size: &str| page(size) < page(&selected.sheet.size);
    if crate::planning::narrowing()
        || !rows.iter().any(|(size, n)| n[2] > 0 && smaller(size))
        || !automatic(spec)
        || !widened_blocks(&selected)
        || spec
            .pages()
            .first()
            .is_some_and(|p| p.0 == selected.sheet.size)
    {
        return Ok(selected);
    }
    let narrowed = crate::planning::narrow_blocks(|| {
        select_scales_widths(analysis, spec, maximise, &mut ForcedTrials::default())
    });
    let rank = |p: &Plan| {
        (
            page(&p.sheet.size),
            std::cmp::Reverse(p.sheet.scale_factor.to_bits()),
        )
    };
    match narrowed {
        Ok(narrowed)
            if keeps_narrowed(&narrowed, &selected) && rank(&narrowed) < rank(&selected) =>
        {
            Ok(narrowed)
        }
        _ => Ok(selected),
    }
}

/// Whether the narrowed drawing *narrowed* is no worse than the drawing *selected*: it uses no
/// more sheets, has no more hard findings and reports no problem more often (#586), apart from
/// the readability warnings [`no_new_problems`] lets it carry.
fn keeps_narrowed(narrowed: &Plan, selected: &Plan) -> bool {
    narrowed.sheets.len() <= selected.sheets.len()
        && model::findings(narrowed).hard <= model::findings(selected).hard
        && no_new_problems(narrowed, selected)
}

/// Whether *plan* reports no problem more often than *other* does. A readability warning of the
/// tidy tier whose code *other* already reports is the kind of warning *other* was accepted
/// with, so it does not count: one more leader along a centre line must not cost a narrowed
/// drawing its smaller paper. Hard findings, the layout failures of [`FAILING_CODES`] (which
/// include losses), an auxiliary view left undrawn, and any code *other* does not report still
/// count per code, as before.
fn no_new_problems(plan: &Plan, other: &Plan) -> bool {
    fn count(p: &Plan) -> std::collections::BTreeMap<&str, usize> {
        p.problems.iter().fold(Default::default(), |mut n, q| {
            *n.entry(q.code.as_str()).or_default() += 1;
            n
        })
    }
    let tidy = |q: &model::Problem| {
        let labels = q.labels();
        q.severity == "warning"
            && labels.impact == crate::finding::Impact::Readability
            && labels.tier == crate::finding::Tier::Tidy
            && !model::hard_layout(q)
            && !FAILING_CODES.contains(&q.code.as_str())
            // A requested auxiliary view left undrawn loses information.
            && q.code != "auxiliary_unplaceable"
    };
    let before = count(other);
    count(plan).into_iter().all(|(code, n)| {
        let accepted = before.get(code).copied().unwrap_or(0);
        n <= accepted || (accepted > 0 && plan.problems.iter().filter(|q| q.code == code).all(tidy))
    })
}

pub(crate) fn widening_gdt(g: &crate::dims::gdt::PlannedGdt) -> bool {
    g.kind == "control_frame"
}

pub(crate) fn widening_dimension(d: &crate::dims::PlannedDimension) -> bool {
    d.measurements
        .iter()
        .any(|m| m.feature == "step_level" && m.parameter.starts_with("step_height.length"))
}

/// Whether *plan* draws anything the narrowed selection charges for widening a block: a
/// feature control frame or a step-height dimension (#586).
pub(crate) fn widened_blocks(plan: &Plan) -> bool {
    plan.gdt
        .iter()
        .any(|g| g.placed.is_some() && widening_gdt(g))
        || plan
            .dimensions
            .iter()
            .any(|d| d.placed.is_some() && widening_dimension(d))
}

fn select_scales_widths(
    analysis: &Analysis,
    spec: &Spec,
    maximise: bool,
    forced_trials: &mut ForcedTrials,
) -> Result<Plan, Invalid> {
    // The displaced drawing is the actual paper-policy choice, not an
    // escalated estimate or a fill winner on different paper.
    let seed = model::plan_automatic(analysis, spec)?;
    let baseline = if maximise && automatic(spec) {
        if crate::auxiliary::automatic_in(&seed) {
            return select_auxiliary_paper(analysis, spec, &seed);
        }
        select_scales_from(analysis, spec, false, forced_trials, seed)?
    } else {
        seed
    };
    select_scales_from(analysis, spec, maximise, forced_trials, baseline)
}

fn select_scales_from(
    analysis: &Analysis,
    spec: &Spec,
    maximise: bool,
    forced_trials: &mut ForcedTrials,
    baseline: Plan,
) -> Result<Plan, Invalid> {
    if !automatic(spec) {
        return Ok(baseline);
    }
    let intent = baseline.spec.clone();
    let mut reference = if maximise {
        finished_preview(analysis, spec, &intent, &baseline, None)?
    } else {
        baseline.clone()
    };
    // A smaller broken first estimate must not impose a tighter route budget
    // than the actual unbroken drawing. Keep it as the drawable reference.
    let unbroken_routes = if maximise && let Some(unbroken) = crate::broken::without(spec) {
        let shown = select(analysis, &unbroken)?;
        Some(finished_preview(
            analysis,
            &unbroken,
            &shown.spec,
            &shown,
            None,
        )?)
    } else {
        None
    };
    // The inner recovery can itself enlarge a valid first estimate before the
    // preferred-scale pass starts. Do not inherit a new finite-chain contact
    // merely by calling that enlargement the base; repair its actual leader ink.
    if maximise && model::findings(&baseline).clean() {
        let ids = crate::dims::contacts::fixed_stroke_contacts(&reference)
            .into_iter()
            .flat_map(|p| {
                p.subjects
                    .into_iter()
                    .filter(|id| reference.dimensions.iter().any(|d| &d.id == id))
            })
            .collect::<BTreeSet<_>>();
        if !ids.is_empty() {
            let first = model::plan_escalated(analysis, spec)?;
            if first.sheet.size == baseline.sheet.size
                && first.sheet.scale_factor < baseline.sheet.scale_factor
                && model::findings(&first).clean()
                && model::undrawn_gdt(&first) == 0
            {
                let mut original = finished_preview(analysis, spec, &intent, &first, None)?;
                model::finish_selected(analysis, &mut original);
                crate::planning::isolated(analysis, || {
                    crate::dims::callout_routes::finish_new_contacts(
                        analysis,
                        spec,
                        &mut reference,
                        &ids,
                        &original,
                    )
                });
                crate::dims::contacts::report(analysis, &mut reference);
            }
        }
    }
    let effective = crate::spec_gdt::effective(analysis, &intent)?;
    let fit = effective.as_ref();
    let radius_reference = model::radius_edit_reference(analysis, &intent, true);
    let floor = readable_floor(fit, &baseline, spec).max(if maximise {
        reduction_floor(fit, &baseline)
    } else {
        0.
    });
    // The displaced finished drawing is immutable throughout this pass. Its
    // geometric readability evidence is independent of the candidate recipe.
    let prepared_reference = maximise.then(|| failures(fit, &reference, floor));
    let estimate = if maximise {
        forced_trials
            .estimate
            .clone()
            .unwrap_or_else(|| Estimate::new(fit, &baseline))
    } else {
        let estimate = Estimate::new(fit, &baseline);
        forced_trials.estimate = Some(estimate.clone());
        forced_trials.compact_estimate = Some(estimate.compact_bound(fit, &baseline));
        estimate
    };
    let compact_estimate = forced_trials
        .compact_estimate
        .clone()
        .unwrap_or_else(|| estimate.compact_bound(fit, &baseline));
    let geometry = if maximise && spec.sheet.dimension_spacing.is_none() {
        compact_estimate
    } else {
        estimate.clone()
    };
    // Unset spacing may fall back to compact lanes; an explicit choice holds for every trial.
    let fallback = spec.sheet.dimension_spacing.is_none();
    let automatic_auxiliary = crate::auxiliary::automatic_in(&baseline);
    let hard = spec
        .sheets
        .as_ref()
        .and_then(|s| s.max)
        .unwrap_or(if automatic_auxiliary { 1 } else { 9 });
    let reference_angles =
        (!crate::nominal::comparison()).then(|| model::angular_losses(&reference));
    let reference_fits = std::cell::OnceCell::new();
    let complete_reference = || {
        *reference_fits.get_or_init(|| {
            model::findings(&reference).clean() && sheet_fit::inside_frames(fit, &reference)
        })
    };
    let same_scale_angle_neighbour = std::cell::Cell::new(false);
    let mut candidates = Vec::new();
    let mut search_trace = Vec::new();
    // A2 and larger are for parts that need them at 1:1 (maintainer, 2026-10-15), as in the
    // automatic search: a part whose views fit A3 full size is not offered a large sheet.
    let small = std::cell::OnceCell::new();
    let barred = |size: &str| {
        spec.sheet.size.is_none()
            && (spec.pages().iter().position(|p| p.0 == size))
                .is_some_and(|i| i >= model::LARGE_SHEET)
            && *small.get_or_init(|| model::fits_a3_at_full_size(fit, &baseline))
    };
    // Nor does it keep the large sheet the first search ended on, unless every smaller one
    // clips the drawing or leaves out something the large one draws (#671).
    let kept = sheet_fit::inside_frames(fit, &baseline).then(|| baseline.clone());
    let oversized = !maximise && kept.is_some() && barred(&baseline.sheet.size);
    let mut best = kept.clone().filter(|_| !oversized);
    // Whole-view allocations are independent of a count bound once they fit.
    let mut separated = std::collections::BTreeMap::<(String, u64), Option<Plan>>::new();
    let mut scale_sources = std::collections::BTreeMap::<u64, Option<Plan>>::new();
    let mut unblocked = std::collections::BTreeMap::<(String, u64, bool), Plan>::new();
    let first_estimate = std::cell::OnceCell::new();
    for (size, max) in requests(spec)
        .into_iter()
        .filter(|(_, count)| *count <= hard as usize)
    {
        if barred(size) {
            candidates.push(Candidate {
                size: size.into(),
                preferred_max_size: String::new(),
                preferred_max_sheets: 0,
                max,
                outcome: "not offered: the views fit A3 at 1:1; large sheets are for larger parts"
                    .into(),
                kind: None,
                scales: Vec::new(),
            });
            continue;
        }
        let mut scales = Vec::new();
        // No readable standard scale passes the necessary reserved-footprint test: the
        // request is not planned, and its outcome states the shortfall. Otherwise the first
        // trial below always replaces this outcome.
        // Compact lanes may improve a feasible request, but do not revive paper
        // which the reserved annotation bands rule out at every readable scale.
        let request_fits = estimate.scale(size, max, floor).is_some();
        let first = request_fits
            .then(|| geometry.scale(size, max, floor))
            .flatten();
        let ruled_out = first
            .is_none()
            .then(|| estimate.ruled_out(size, max, floor));
        let mut outcome = ruled_out.clone().unwrap_or_default();
        let inherited_floor = readable_floor(fit, &baseline, spec);
        let trials = std::cell::RefCell::new(
            spec.scales().iter().copied()
                .filter(|s| *s + 1e-9 >= inherited_floor)
                .filter_map(|s| {
                    if s+1e-9<floor {
                        return Some(format!("{size} at {}: not planned: reduction below {:.4} readable scale; dimensioned features require 1.5 paper mm, preserving the inherited base {}",model::scale_name(s),floor,baseline.sheet.scale));
                    }
                    if maximise && baseline.sheet.size==size && baseline.sheets.len()<max && (s-baseline.sheet.scale_factor).abs()<1e-9 { return None; }
                    geometry.shortfall(size, max, s).map(|why| {
                        format!("{size} at {}: not planned: {why}", model::scale_name(s))
                    })
                })
                .collect::<Vec<_>>(),
        );
        // Judge each trial as soon as it exists and stop at the largest clean scale.
        let mut judge = |mut plan: Plan,
                         scales: &mut Vec<String>,
                         outcome: &mut String,
                         reuse_reference: bool| {
            let scale = plan.sheet.scale.clone();
            let spacing = plan.sheet.dimension_spacing;
            let result = (|| {
                if !scales.contains(&scale) {
                    scales.push(scale.clone());
                }
                // Witness and contact finishing cannot add a missing profile angle.
                // Leave space drops to the schedule retry, which can replan those views.
                if reference_angles.is_some_and(|n| model::angular_losses(&plan) > n)
                    && complete_reference()
                    && actual_space_drops(&plan) == 0
                {
                    if reference_angles == Some(0)
                        && automatic(spec)
                        && max == 1
                        && plan.sheets.is_empty()
                        && baseline.sheets.is_empty()
                        && plan.sheet.scale_factor == baseline.sheet.scale_factor
                        && model::findings(&plan).clean()
                        && sheet_fit::inside_frames(fit, &plan)
                        && spec
                            .pages()
                            .windows(2)
                            .any(|pair| pair[0].0 == size && pair[1].0 == baseline.sheet.size)
                    {
                        same_scale_angle_neighbour.set(true);
                    }
                    *outcome = format!("refused at {scale}: required profile angles not carried");
                    return None;
                }
                crate::dims::finish_pmi_witness_routes(fit, &mut plan);
                if !maximise && plan.sheet.dimension_spacing == model::DimensionSpacing::Compact {
                    let ids = plan
                        .problems
                        .iter()
                        .filter(|p| {
                            p.code == "leader_through_feature"
                                && !reference
                                    .problems
                                    .iter()
                                    .any(|r| problem_key(r) == problem_key(p))
                        })
                        .flat_map(|p| {
                            p.subjects
                                .iter()
                                .filter(|id| plan.dimensions.iter().any(|d| &d.id == *id))
                                .cloned()
                        })
                        .collect::<BTreeSet<_>>();
                    if !ids.is_empty() {
                        crate::dims::callout_routes::finish_new_contacts(
                            fit, spec, &mut plan, &ids, &reference,
                        );
                    }
                }
                if maximise && let Err(reason) = minimum_reduction_opening(fit, &plan, &reference) {
                    *outcome = reason;
                    return None;
                }
                if !sheet_fit::inside_frames(fit, &plan) {
                    *outcome = format!(
                        "hard rejected: {} at {}",
                        frame_refusal(fit, &plan),
                        plan.sheet.scale
                    );
                    return None;
                }
                // Dropped hole items escalate to a hole table in the final drawing; judge the
                // candidate with the table it would carry before counting its drops.
                if maximise
                    && actual_space_drops(&plan) > 0
                    && let Ok(scheduled) = model::schedule_candidate(analysis, plan.clone())
                    && actual_space_drops(&scheduled) == 0
                    && sheet_fit::inside_frames(fit, &scheduled)
                {
                    let tabulated = scheduled.hole_tables.len() > plan.hole_tables.len();
                    plan = scheduled;
                    plan.sheet.basis += if tabulated {
                        "; dropped hole items tabulated at this scale"
                    } else {
                        "; dropped hole items placed by planning this sheet and scale directly"
                    };
                }
                if maximise
                    && (actual_space_drops(&plan) > 0
                        || model::undrawn_gdt(&plan) > 0
                        || model::hard_layout_codes(&plan)
                            .keys()
                            .any(|c| *c != "page_fit_uncertain"))
                {
                    *outcome = format!(
                        "rejected before final repair: hard findings {:?}; {} space drops; {} undrawn GD&T",
                        model::hard_layout_codes(&plan),
                        actual_space_drops(&plan),
                        model::undrawn_gdt(&plan)
                    );
                    return None;
                }
                if maximise
                    && !reuse_reference
                    && model::findings(&plan).hard == 0
                    && let Err(reason) = usable_prepared(
                        fit,
                        &plan,
                        &reference,
                        floor,
                        None,
                        true,
                        prepared_reference.as_ref(),
                        unbroken_routes.as_ref(),
                    )
                {
                    let repairable = reason
                        .strip_prefix("unreadable ink, required losses or unreadable scale: new ")
                        .is_some_and(|codes| {
                            codes.split(", ").all(|c| {
                                matches!(
                                    c,
                                    "leader_on_extension"
                                        | "leader_along_centreline"
                                        | "leader_centerline_overlap"
                                        | "leader_through_feature"
                                        | "label_section_furniture_overlap"
                                        | "views_overlap"
                                        | "view_on_title_block"
                                        | "page_fit_uncertain"
                                        | "dimension_line_at_note"
                                        | "annotation_leader_crossing"
                                        | "leader_across_view"
                                        | "label_crowded"
                                )
                            })
                        });
                    if !repairable {
                        *outcome = format!(
                            "refused at {}: {reason} ({} hard, {} drops; {})",
                            plan.sheet.scale,
                            model::findings(&plan).hard,
                            model::findings(&plan).dropped,
                            failures(fit, &plan, floor)
                                .into_iter()
                                .map(|(c, _)| c)
                                .collect::<BTreeSet<_>>()
                                .into_iter()
                                .collect::<Vec<_>>()
                                .join(", ")
                        );
                        if let Err(reason) = isolated_contacts_readable(fit, &plan, &reference) {
                            *outcome += &format!("; {reason}");
                        }
                        return None;
                    }
                }
                if maximise {
                    plan = match if reuse_reference {
                        let mut selected = reference.clone();
                        crate::planning::isolated(analysis, || {
                            model::finish_selected(analysis, &mut selected)
                        });
                        Ok(selected)
                    } else {
                        finished_preview(analysis, spec, &intent, &plan, Some(&reference))
                    } {
                        Ok(preview) => preview,
                        Err(error) => {
                            *outcome = format!("final presentation refused: {}", error.message);
                            return None;
                        }
                    };
                }
                let findings = model::findings(&plan);
                let finished_fit = !maximise || model::finished_sheets_fit(fit, &plan);
                if maximise
                    && (findings.hard > 0
                        || actual_space_drops(&plan) > 0
                        || model::undrawn_gdt(&plan) > 0
                        || !finished_fit)
                {
                    *outcome = format!(
                        "rejected: {} hard findings {:?}, {} space drops, {} undrawn GD&T; finished footprints fit {}",
                        findings.hard,
                        model::hard_layout_codes(&plan),
                        actual_space_drops(&plan),
                        model::undrawn_gdt(&plan),
                        finished_fit
                    );
                    return None;
                }
                let usability = if maximise {
                    usable_prepared(
                        fit,
                        &plan,
                        &reference,
                        floor,
                        None,
                        true,
                        prepared_reference.as_ref(),
                        unbroken_routes.as_ref(),
                    )
                } else {
                    usable(fit, &plan, &baseline, floor)
                };
                let reduction = if maximise {
                    reduction_readable(fit, &plan, &reference).and_then(|()| {
                        if complete_reference() {
                            reduction_fills(fit, &plan, &reference)
                        } else {
                            Ok(())
                        }
                    })
                } else {
                    Ok(())
                };
                let reason = match (usability, &reduction) {
                    (Ok(()), Ok(())) => return Some(plan),
                    (Err(reason), _) => reason,
                    (Ok(()), Err(reason)) => reason.clone(),
                };
                let seed_contacts = !maximise
                    && plan.sheets.is_empty()
                    && model::findings(&plan).clean()
                    && model::undrawn_gdt(&plan) == 0
                    && !plan
                        .problems
                        .iter()
                        .any(|p| p.code != "leader_on_extension" && layout_problem(p))
                    && model::finished_items_fit(fit, &plan)
                    && (crate::nominal::comparison()
                        || !crate::dims::converging_terminations(fit, &plan))
                    && first_estimate
                        .get_or_init(|| model::plan_escalated(analysis, spec).ok())
                        .as_ref()
                        .is_some_and(|base| {
                            base.sheet.size == plan.sheet.size
                                && base.sheet.scale == plan.sheet.scale
                                && model::findings(base).clean()
                                && model::undrawn_gdt(base) == 0
                                && model::finished_items_fit(fit, base)
                                && !base
                                    .problems
                                    .iter()
                                    .any(|p| p.code != "leader_on_extension" && layout_problem(p))
                                && crowded_labels(&plan) <= crowded_labels(base)
                                && usable_prepared(
                                    fit,
                                    &plan,
                                    &baseline,
                                    floor,
                                    Some(base),
                                    false,
                                    prepared_reference.as_ref(),
                                    unbroken_routes.as_ref(),
                                )
                                .is_ok()
                        });
                let readability = if maximise {
                    isolated_contacts_readable(fit, &plan, &reference)
                } else {
                    Ok(())
                };
                let isolated_contacts = maximise
                    && reduction.is_ok()
                    && readability.is_ok()
                    && !plan
                        .problems
                        .iter()
                        .any(|p| p.code != "leader_on_extension" && layout_problem(p))
                    && usable_prepared(
                        fit,
                        &plan,
                        &reference,
                        floor,
                        Some(&plan),
                        true,
                        prepared_reference.as_ref(),
                        unbroken_routes.as_ref(),
                    )
                    .is_ok();
                if seed_contacts || isolated_contacts {
                    plan.sheet.basis +=
                        "; isolated cosmetic leader/extension contacts retain this fitting pair";
                    return Some(plan);
                }
                *outcome = format!(
                    "refused at {}: {reason} ({} hard, {} drops; {})",
                    plan.sheet.scale,
                    model::findings(&plan).hard,
                    model::findings(&plan).dropped,
                    failures(fit, &plan, floor)
                        .into_iter()
                        .map(|(code, _)| code)
                        .collect::<BTreeSet<_>>()
                        .into_iter()
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                if let Err(refusal) = readability {
                    *outcome += &format!("; {refusal}");
                }
                // Among small sheets for a part barred from large ones, one that draws everything
                // comes first, however crowded, and equals differ by what is unreadable.
                let better = |b: &Plan| {
                    let Some(large) = kept.as_ref().filter(|_| oversized) else {
                        return rank(&plan) < rank(b);
                    };
                    let key = |p: &Plan| (lost(p, large), rank(p));
                    let (new, old) = (key(&plan), key(b));
                    new < old
                        || new == old
                            && failures(fit, &plan, floor).len() < failures(fit, b, floor).len()
                };
                if !maximise && best.as_ref().is_none_or(better) {
                    best = Some(plan);
                }
                None
            })();
            let reported = result.as_ref().map_or_else(
                || outcome.clone(),
                |p| {
                    format!(
                        "valid and complete; usable; {} final annotation conflicts",
                        model::ink_findings(p)
                    )
                },
            );
            trials
                .borrow_mut()
                .push(format!("{size} at {scale} ({spacing:?}): {reported}"));
            result
        };
        let mut chosen = None;
        // Smallest paper first; on it try every geometrically possible preferred
        // scale in descending order. Empty annotation reservations cannot cap scale.
        let mut steps: Vec<_> = first
            .into_iter()
            .flat_map(|largest| {
                spec.scales()
                    .iter()
                    .copied()
                    .filter(move |s| *s <= largest && *s + 1e-9 >= floor)
            })
            .collect();
        // The next sheet already proves this small part reads at full size or
        // larger. Keep looking for full-size ink on the smaller sheet when
        // its annotation bands also fit there at 1:1.
        let full_size_neighbour = !crate::nominal::comparison()
            && size == spec.pages()[0].0
            && baseline.sheet.size == spec.pages()[1].0
            && baseline.sheet.scale_factor >= 1.0
            && baseline.sheets.is_empty()
            && estimate.shortfall(size, max, 1.0).is_none()
            && model::sparse_at_full_size(fit, &baseline);
        // A conservative band estimate cannot discard the drawing already
        // proved by the inner planner. Recheck its finished ink at this pair.
        if maximise
            && baseline.sheet.size == size
            && baseline.sheets.len() < max
            && baseline.sheet.scale_factor + 1e-9 >= floor
            && !steps.contains(&baseline.sheet.scale_factor)
        {
            steps.push(baseline.sheet.scale_factor);
            steps.sort_by(|a, b| b.total_cmp(a));
        }
        if !maximise {
            let baseline_fits = baseline.sheet.size == size && baseline.sheets.len() < max;
            if baseline_fits {
                outcome = "automatic baseline reused".into();
                chosen = judge(baseline.clone(), &mut scales, &mut outcome, true);
            } else {
                // The finished baseline's whole annotated views, repacked at its own
                // (roomiest) scale, cost no new plan: try them before any forced trial.
                let split = separated
                    .entry((size.into(), baseline.sheet.scale_factor.to_bits()))
                    .or_insert_with(|| {
                        crate::sheets::separate_views(fit, &baseline, size, hard as usize)
                            .or_else(|| crate::sheets::reflow_tall_tables(fit, &baseline, size))
                    });
                if let Some(plan) = split.as_ref().filter(|p| p.sheets.len() < max) {
                    chosen = judge(plan.clone(), &mut scales, &mut outcome, false);
                }
            }
            // At most one smaller readable standard scale: a crowded estimate may
            // read cleanly one step down on the same paper.
            steps = first
                .into_iter()
                .flat_map(|scale| {
                    std::iter::once(scale).chain(
                        spec.scales()
                            .iter()
                            .copied()
                            .find(|s| *s < scale && *s + 1e-9 >= floor),
                    )
                })
                .collect();
            if chosen.is_some() {
                steps.clear();
            } else if baseline_fits {
                // A refused baseline still earns one smaller readable scale on its own paper
                // before a larger sheet is tried.
                steps = spec
                    .scales()
                    .iter()
                    .copied()
                    .find(|s| *s < baseline.sheet.scale_factor && *s + 1e-9 >= floor)
                    .into_iter()
                    .collect();
            }
        }
        if full_size_neighbour {
            steps.retain(|&scale| scale >= 1.0);
        }
        // This paper already carries all angles at the scale at which the
        // immediately smaller fitting sheet lost them.
        if same_scale_angle_neighbour.get() && size == baseline.sheet.size {
            steps.retain(|&scale| scale == baseline.sheet.scale_factor);
        }
        // The compact fallback keeps a drawing on one sheet of this paper; a split keeps
        // normal lanes (pinned replay across whole-view sheets is not yet reliable).
        let compact = fallback && max == 1;
        'scales: for scale in steps {
            if maximise
                && baseline.sheet.size == size
                && baseline.sheet.scale_factor == scale
                && baseline.sheets.len() < max
            {
                // Maximisation may improve the existing drawing, never disqualify
                // it and then search A0 repeatedly for a stricter replacement.
                search_trace.extend(trials.borrow().iter().map(|t| {
                    if max > 1 {
                        format!("{t} [sheet limit {max}]")
                    } else {
                        t.clone()
                    }
                }));
                return retained_base(
                    analysis,
                    baseline,
                    reference,
                    candidates,
                    scales,
                    search_trace,
                );
            }
            if !scales.contains(&model::scale_name(scale)) {
                scales.push(model::scale_name(scale));
            }
            // Normal spacing first, then a compact presentation at the same scale.
            // The full scale search also retries readable ink: a clean compact
            // candidate must not lose to smaller geometry or larger paper.
            let mut cramped_first = None;
            let mut lanes_may_help = true;
            for spaced in [false, true] {
                if spaced && (!compact || cramped_first == Some(false) || !lanes_may_help) {
                    if compact {
                        trials.borrow_mut().push(format!(
                            "{size} at {} (Compact): not planned: {}",
                            model::scale_name(scale),
                            if cramped_first == Some(false) {
                                "the normal-spacing refusal is not a shortage of lane space"
                            } else {
                                "compact lanes cannot cure the frame shortfall"
                            }
                        ));
                    }
                    continue;
                }
                if maximise
                    && !spaced
                    && let Some(why) = estimate.shortfall(size, max, scale)
                {
                    trials.borrow_mut().push(format!(
                        "{size} at {} (Normal): banded pre-filter: {why}",
                        model::scale_name(scale)
                    ));
                    cramped_first = Some(true);
                    continue;
                }
                let key = (size.to_string(), scale.to_bits(), spaced);
                let cached = (max > 1).then(|| unblocked.get(&key).cloned()).flatten();
                let mut forced = intent.clone();
                forced.binding = spec.binding.clone();
                forced.sheet.size = Some(size.into());
                forced.sheet.scale = Some(model::scale_name(scale));
                forced.sheets.get_or_insert_with(Default::default).max = Some(max as u32);
                if spaced {
                    forced.sheet.dimension_spacing = Some(model::DimensionSpacing::Compact);
                }
                omit_absent_details(fit, &mut forced, &baseline, scale);
                let plan = match cached.map(Ok).unwrap_or_else(|| {
                    let trial_key = (
                        size.to_string(),
                        scale.to_bits(),
                        forced.sheet.dimension_spacing == Some(model::DimensionSpacing::Compact),
                        max,
                    );
                    forced_trials
                        .plans
                        .entry(trial_key)
                        .or_insert_with(|| {
                            crate::planning::fixed_pair_with_radius_reference(
                                radius_reference.as_ref(),
                                || model::plan_automatic(analysis, &forced),
                            )
                        })
                        .clone()
                }) {
                    Ok(plan) => plan,
                    Err(e) => {
                        outcome = format!("cannot plan: {}", e.message);
                        trials
                            .borrow_mut()
                            .push(format!("{size} at {}: {outcome}", model::scale_name(scale)));
                        continue;
                    }
                };
                let plan = if maximise
                    && max == 1
                    && !sheet_fit::inside_frames(fit, &plan)
                    && actual_space_drops(&plan) == 0
                {
                    crate::sheets::reflow_outside_auxiliaries(fit, &plan).unwrap_or(plan)
                } else {
                    plan
                };
                // The slots' height ladder left this sheet and scale no room, and the planner's
                // own doubt of the pair still stands: plan it once more with the ladder at lane
                // pitch, and judge that drawing where it has the room. A trial with room is
                // never planned again, so every drawing the slots hold is the one they made.
                let default_paper = size == "A4" && max == 1;
                let plan = if doubted_without_room(fit, &plan, default_paper) {
                    let trial_key = (
                        size.to_string(),
                        scale.to_bits(),
                        forced.sheet.dimension_spacing == Some(model::DimensionSpacing::Compact),
                        max,
                    );
                    let lanes = forced_trials
                        .lane_plans
                        .entry(trial_key)
                        .or_insert_with(|| {
                            lane_attempt(fit, default_paper, || {
                                crate::planning::fixed_pair_with_radius_reference(
                                    radius_reference.as_ref(),
                                    || model::plan_automatic(analysis, &forced),
                                )
                            })
                        })
                        .clone();
                    lanes.unwrap_or(plan)
                } else {
                    plan
                };
                // A complete single sheet is what a larger count permission returns too
                // (the planner's max-only shortcut), so later counts reuse it unplanned.
                let complete = max == 1
                    && model::findings(&plan).clean()
                    && model::undrawn_gdt(&plan) == 0
                    && sheet_fit::inside_frames(fit, &plan);
                if (max > 1 && !plan.sheet.basis.contains("blocked by sheets.max")) || complete {
                    unblocked.insert(key, plan.clone());
                }
                // Only a lack of room (clipping, hard layout findings or space drops)
                // earns compact spacing or the smaller scale; a routing refusal would only
                // repeat itself.
                let frame_conflict = !frame_conflicts(&plan).is_empty();
                let default_frame_conflict = default_paper && frame_conflict;
                let findings = model::findings(&plan);
                let cramped = lacks_room(fit, &plan, default_paper);
                cramped_first = if spaced && !cramped {
                    // Once compact ink fits, a remaining routing refusal does not
                    // earn a smaller scale merely because normal lanes were cramped.
                    Some(false)
                } else {
                    cramped_first.or(Some(cramped))
                };
                if compact && cramped && !spaced {
                    lanes_may_help = default_frame_conflict || compact_may_help(fit, &plan);
                }
                let only_estimate = model::hard_layout_codes(&plan)
                    .keys()
                    .all(|code| *code == "page_fit_uncertain");
                let replay_explicit = size == "A4"
                    && max == 1
                    && (frame_conflict
                        || plan.problems.iter().any(|p| p.code == "page_fit_uncertain"))
                    && only_estimate
                    && findings.dropped == 0
                    && model::undrawn_gdt(&plan) == 0
                    && sheet_fit::inside_frames(fit, &plan);
                chosen = judge(plan, &mut scales, &mut outcome, false);
                if chosen.is_some() {
                    break 'scales;
                }
                // Default A4 earns its clean explicit presentation before
                // spending more paper on an empty reservation-frame conflict.
                // The bounded replay is judged by the same physical fit, loss,
                // readability and crossing gates.
                if replay_explicit
                    && let Ok(Some(explicit)) = model::explicit_fit_candidate(analysis, &forced)
                {
                    chosen = judge(explicit, &mut scales, &mut outcome, false);
                    if chosen.is_some() {
                        break 'scales;
                    }
                }
                // A smaller readable scale may fit individual views even when
                // the unrestricted reference's scale cannot. Plan its ink on
                // roomy paper, then reuse whole-view allocation; never pack a
                // cramped small-paper plan after it has already lost items.
                if !spaced && max > 1 && scale < baseline.sheet.scale_factor {
                    let source = scale_sources.entry(scale.to_bits()).or_insert_with(|| {
                        let mut wide = forced.clone();
                        wide.sheet.size = Some("A0".into());
                        wide.sheets.get_or_insert_with(Default::default).max = Some(hard);
                        crate::planning::fixed_pair_with_radius_reference(
                            radius_reference.as_ref(),
                            || model::plan_automatic(analysis, &wide),
                        )
                        .ok()
                    });
                    let split = separated
                        .entry((size.into(), scale.to_bits()))
                        .or_insert_with(|| {
                            let source = source.as_ref()?;
                            crate::sheets::separate_views(fit, source, size, hard as usize)
                                .or_else(|| crate::sheets::reflow_tall_tables(fit, source, size))
                        });
                    if let Some(plan) = split.as_ref().filter(|p| p.sheets.len() < max) {
                        chosen = judge(plan.clone(), &mut scales, &mut outcome, false);
                        if chosen.is_some() {
                            break 'scales;
                        }
                    }
                }
            }
            if !maximise && cramped_first == Some(false) {
                break;
            }
        }
        search_trace.extend(trials.borrow().iter().map(|t| {
            if max > 1 {
                format!("{t} [sheet limit {max}]")
            } else {
                t.clone()
            }
        }));
        if let Some(mut plan) = chosen {
            illegible_shortfall(fit, spec, &baseline, &mut plan);
            let reason = format!(
                "{size}: usable at {} ({} sheet(s)){}; nothing clipped, readable scale, no unreadable ink or required losses",
                plan.sheet.scale,
                1 + plan.sheets.len(),
                if plan.sheet.dimension_spacing == model::DimensionSpacing::Compact {
                    " with compact dimension spacing"
                } else {
                    ""
                }
            );
            candidates.push(Candidate {
                size: size.into(),
                preferred_max_size: String::new(),
                preferred_max_sheets: 0,
                max,
                outcome: reason.clone(),
                kind: None,
                scales,
            });
            if plan.sheet.basis != baseline.sheet.basis {
                plan.sheet.basis += &format!(
                    "; {} {} at {}: {}",
                    if maximise {
                        "base choice before scale maximisation"
                    } else {
                        "inner planner reference before paper preferences"
                    },
                    baseline.sheet.size,
                    baseline.sheet.scale,
                    baseline.sheet.basis
                );
            }
            plan.sheet.basis += &format!(
                "; {} preferred scale trials: {}",
                if maximise {
                    "largest-clean-scale search"
                } else {
                    "initial paper search"
                },
                search_trace.join("; ")
            );
            if maximise {
                note_scale_limits(&mut plan, &search_trace);
                plan.sheet.basis += &format!(
                    "; initial automatic reference {} at {}",
                    baseline.sheet.size, baseline.sheet.scale
                );
                for problem in plan
                    .problems
                    .iter_mut()
                    .filter(|p| p.code == "layout_recovery_exhausted")
                {
                    problem.message += &format!(
                        " Largest-clean-scale search tried: {}.",
                        search_trace.join("; ")
                    );
                }
                selected_trial_basis(&mut plan);
            }
            return Ok(finish_choice(plan, &intent, candidates, &reason));
        }
        let kind = (ruled_out.as_ref() == Some(&outcome)).then(|| RULED_OUT.to_string());
        candidates.push(Candidate {
            size: size.into(),
            preferred_max_size: String::new(),
            preferred_max_sheets: 0,
            max,
            outcome,
            kind,
            scales,
        });
    }
    if maximise {
        return retained_base(
            analysis,
            baseline,
            reference,
            candidates,
            Vec::new(),
            search_trace,
        );
    }
    let best = match (best, kept) {
        (Some(b), Some(k)) if oversized && lost(&b, &k) > lost(&k, &k) => Some(k),
        (b, k) => b.or(k),
    };
    let mut best = if best.is_none() && automatic_auxiliary {
        let mut ordinary = spec.clone();
        ordinary.sheets.get_or_insert_with(Default::default).max = Some(hard);
        let mut plan = crate::planning::without_automatic_auxiliaries(|| {
            select_scales_full(analysis, &ordinary, false, &mut ForcedTrials::default())
        })?;
        let ids: BTreeSet<_> = baseline
            .views
            .iter()
            .filter(|v| {
                v.auxiliary.is_some() && v.basis.starts_with("automatic auxiliary projection")
            })
            .map(|v| &v.id)
            .chain(
                baseline
                    .problems
                    .iter()
                    .filter(|p| crate::auxiliary::automatic_unplaceable(p))
                    .flat_map(|p| &p.refs),
            )
            .collect();
        plan.problems.extend(
            ids.into_iter()
                .map(|id| crate::auxiliary::unplaceable(spec, id, true)),
        );
        plan
    } else {
        best.ok_or_else(|| Invalid {
            path: None,
            also: Vec::new(),
            message: "No unclipped automatic drawing fits on supported paper within sheets.max; increase sheets/max or state an explicit layout.".into(),
            choices: vec!["sheets/max".into(),"sheet/size".into()],
        })?
    };
    let mut subjects = vec!["sheet".to_string()];
    let message = if oversized && !barred(&best.sheet.size) {
        // Its hole locations too close to read are why a larger sheet looked better: name them.
        let mut close = Vec::new();
        let drawn = |d: &crate::dims::PlannedDimension| d.placed.is_some();
        for (d, near) in model::crowded_locations(&best)
            .into_iter()
            .filter(|(d, near)| drawn(d) && near.is_none_or(drawn))
        {
            subjects.push(d.id.clone());
            close.push(match near {
                Some(n) => {
                    subjects.push(n.id.clone());
                    format!("{} and {}", n.label, d.label)
                }
                None => d.label.clone(),
            });
        }
        let mut seen = BTreeSet::new();
        subjects.retain(|s| seen.insert(s.clone()));
        let close = if close.is_empty() {
            String::new()
        } else {
            format!(
                " Its locations {} are too close together to read easily.",
                close.join("; ")
            )
        };
        let practical = spec.pages()[model::LARGE_SHEET - 1].0;
        format!(
            "No usable automatic layout was found up to {practical}, and the larger sheets are for parts whose views do not fit {practical} at 1:1; the least-bad drawing is kept.{close} Its remaining limitations are reported."
        )
    } else {
        "No usable automatic layout was found through A0 within sheets.max; the least-bad unclipped candidate is retained. Its remaining layout, readability and required-information limitations are reported.".into()
    };
    best.problems.push(model::Problem {
        id: "p:layout_recovery_exhausted:sheet-preferences".into(),
        code: "layout_recovery_exhausted".into(),
        severity: "warning".into(),
        message,
        subjects,
        ..Default::default()
    });
    if maximise {
        best.spec = intent.clone();
        best = finished_preview(analysis, spec, &intent, &best, None)?;
        model::finish_selected(analysis, &mut best);
        selected_trial_basis(&mut best);
    }
    best.sheet.basis += &format!(
        "; {} preferred scale trials: {}",
        if maximise {
            "largest-clean-scale search"
        } else {
            "initial paper search"
        },
        search_trace.join("; ")
    );
    let reason = "least-bad unclipped candidate; supported-paper search exhausted";
    Ok(finish_choice(best, &intent, candidates, reason))
}

/// Add the projections at the ordinary drawing's scale before trying reductions.
fn select_auxiliary_paper(analysis: &Analysis, spec: &Spec, seed: &Plan) -> Result<Plan, Invalid> {
    let mut ordinary = crate::planning::without_automatic_auxiliaries(|| {
        crate::planning::isolated(analysis, || select(analysis, spec))
    })?;
    let intent = &seed.spec;
    let effective = crate::spec_gdt::effective(analysis, intent)?;
    let fit = effective.as_ref();
    let scale = ordinary.sheet.scale_factor;
    let floor = readable_floor(fit, &ordinary, spec);
    let pages = spec.pages();
    let initial_page = pages
        .iter()
        .position(|page| page.0 == ordinary.sheet.size)
        .unwrap_or(0);
    let limit = spec.sheets.as_ref().and_then(|s| s.max).unwrap_or(1);
    let requested = seed
        .views
        .iter()
        .filter(|v| crate::auxiliary::is_automatic_view(v))
        .map(|v| v.id.as_str())
        .chain(
            seed.problems
                .iter()
                .filter(|p| crate::auxiliary::automatic_unplaceable(p))
                .flat_map(|p| p.refs.iter().map(String::as_str)),
        )
        .collect::<BTreeSet<_>>();
    let scales = std::iter::once(scale).chain(
        spec.scales()
            .iter()
            .copied()
            .filter(|s| *s + 1e-9 >= floor && *s < scale - 1e-9),
    );
    let mut candidates = Vec::new();
    let mut search_trace = Vec::new();
    for factor in scales {
        let start = if factor == scale { initial_page } else { 0 };
        for &(size, ..) in &pages[start..] {
            for max in 1..=limit {
                let mut forced = intent.clone();
                forced.binding = spec.binding.clone();
                forced.sheet.size = Some(size.into());
                let scale_name = model::scale_name(factor);
                forced.sheet.scale = Some(scale_name.clone());
                forced.sheets.get_or_insert_with(Default::default).max = Some(max);
                let mut result =
                    try_auxiliary_pair(analysis, fit, &forced, &ordinary, &requested, seed);
                let mut trace = |spacing: model::DimensionSpacing,
                                 result: &Result<Plan, String>| {
                    let outcome = result
                        .as_ref()
                        .map_or_else(|reason| reason.as_str(), |_| "usable");
                    search_trace.push(format!("{size} at {scale_name} ({spacing:?}): {outcome}"));
                };
                trace(forced.sheet.dimension_spacing.unwrap_or_default(), &result);
                if let Err(normal) = &result
                    && spec.sheet.dimension_spacing.is_none()
                {
                    forced.sheet.dimension_spacing = Some(model::DimensionSpacing::Compact);
                    let compact =
                        try_auxiliary_pair(analysis, fit, &forced, &ordinary, &requested, seed);
                    trace(model::DimensionSpacing::Compact, &compact);
                    result = compact.map_err(|compact| {
                        format!("normal spacing: {normal}; compact spacing: {compact}")
                    });
                }
                let outcome = match &result {
                    Ok(plan) => format!(
                        "usable at {scale_name} with automatic auxiliary views{}",
                        if plan.sheet.dimension_spacing == model::DimensionSpacing::Compact {
                            " and compact spacing"
                        } else {
                            ""
                        }
                    ),
                    Err(reason) => format!("{scale_name}: {reason}"),
                };
                candidates.push(Candidate {
                    size: size.into(),
                    max: max as usize,
                    scales: vec![scale_name],
                    outcome,
                    kind: None,
                    preferred_max_size: String::new(),
                    preferred_max_sheets: 0,
                });
                if let Ok(mut plan) = result {
                    let reason = format!(
                        "automatic auxiliary views fit at {}; ordinary drawing was {} at {}",
                        plan.sheet.scale, ordinary.sheet.size, ordinary.sheet.scale
                    );
                    // The ordinary search already judged the smaller papers.
                    // Keep those decisions ahead of the auxiliary trials.
                    let mut ordinary_trials = ordinary.sheet_candidates;
                    ordinary_trials.retain(|trial| {
                        pages[..initial_page]
                            .iter()
                            .any(|page| page.0 == trial.size)
                    });
                    for trial in &mut ordinary_trials {
                        trial.outcome =
                            format!("without automatic auxiliary views: {}", trial.outcome);
                    }
                    ordinary_trials.append(&mut candidates);
                    plan.sheet.basis += &format!(
                        "; {reason}: {}; automatic auxiliary scale trials: {}",
                        ordinary.sheet.basis,
                        search_trace.join("; ")
                    );
                    selected_trial_basis(&mut plan);
                    return Ok(finish_choice(plan, intent, ordinary_trials, &reason));
                }
            }
        }
    }
    ordinary.problems.extend(
        seed.problems
            .iter()
            .filter(|p| {
                p.code == "auxiliary_unplaceable" && !crate::auxiliary::automatic_unplaceable(p)
            })
            .cloned(),
    );
    for id in requested {
        let mut problem = crate::auxiliary::unplaceable(spec, id, true);
        if let Some(aux) = seed
            .views
            .iter()
            .find(|v| v.id == id)
            .and_then(|v| v.auxiliary.as_ref())
        {
            if aux.anchor.starts_with("f:") {
                problem.subjects.push(aux.anchor.clone());
            }
            problem.subjects.extend(aux.members.iter().cloned());
        } else if let Some(existing) = seed.problems.iter().find(|p| p.id == problem.id) {
            problem.subjects.clone_from(&existing.subjects);
        }
        ordinary.problems.push(problem);
    }
    let reason = "supported paper and readable scales exhausted for automatic auxiliary views";
    ordinary.sheet.basis += &format!(
        "; automatic auxiliary scale trials: {}",
        search_trace.join("; ")
    );
    let mut ordinary_trials = std::mem::take(&mut ordinary.sheet_candidates);
    ordinary_trials.append(&mut candidates);
    Ok(finish_choice(ordinary, intent, ordinary_trials, reason))
}

fn try_auxiliary_pair(
    analysis: &Analysis,
    fit: &Analysis,
    forced: &Spec,
    ordinary: &Plan,
    requested: &BTreeSet<&str>,
    seed: &Plan,
) -> Result<Plan, String> {
    let judge =
        |plan: &Plan| place_auxiliary_pair(analysis, fit, forced, ordinary, requested, plan);
    let max = forced.sheets.as_ref().and_then(|s| s.max).unwrap_or(1) as usize;
    if forced.sheet.size.as_ref() == Some(&seed.sheet.size)
        && forced.sheet.scale.as_ref() == Some(&seed.sheet.scale)
        && forced.sheet.dimension_spacing.unwrap_or_default() == seed.sheet.dimension_spacing
        && seed.sheets.len() < max
        && let Ok(plan) = judge(seed)
    {
        return Ok(plan);
    }
    let pair = crate::planning::fixed_pair(|| model::plan_automatic(analysis, forced))
        .map_err(|e| e.message)
        .and_then(|plan| judge(&plan));
    if pair.is_err()
        && max == 1
        && let Ok(Some(explicit)) = model::explicit_fit_candidate(analysis, forced)
        && let Ok(plan) = judge(&explicit)
    {
        return Ok(plan);
    }
    pair
}

fn place_auxiliary_pair(
    analysis: &Analysis,
    fit: &Analysis,
    forced: &Spec,
    ordinary: &Plan,
    requested: &BTreeSet<&str>,
    plan: &Plan,
) -> Result<Plan, String> {
    if !requested
        .iter()
        .all(|id| plan.views.iter().any(|v| v.id == *id))
        || plan
            .problems
            .iter()
            .any(crate::auxiliary::automatic_unplaceable)
    {
        return Err("automatic auxiliary view could not be placed".into());
    }
    // Use the forced controls while settling ink, so a late paper remedy
    // cannot change the pair being judged. Publish the migrated intent later.
    let mut plan = finished_preview(analysis, forced, &plan.spec, plan, Some(ordinary))
        .map_err(|e| e.message)?;
    if forced.sheet.size.as_ref() != Some(&plan.sheet.size)
        || forced.sheet.scale.as_ref() != Some(&plan.sheet.scale)
    {
        return Err("finishing changed the trial paper or scale".into());
    }
    if !sheet_fit::inside_frames(fit, &plan) {
        if let Some(reflowed) = crate::sheets::reflow_outside_auxiliaries(fit, &plan) {
            plan = reflowed;
        }
        if !sheet_fit::inside_frames(fit, &plan) {
            return Err("ink leaves the drawable frame".into());
        }
    }
    if !model::carries_required_with_location_chains(fit, ordinary, &plan)
        || model::undrawn_gdt(&plan) > model::undrawn_gdt(ordinary)
        || actual_space_drops(&plan) > actual_space_drops(ordinary)
    {
        return Err("required annotation could not be retained".into());
    }
    let crowded = |plan: &Plan| {
        plan.problems
            .iter()
            .filter(|p| p.code == "label_crowded")
            .count()
    };
    if crowded(&plan) > crowded(ordinary) {
        return Err("automatic auxiliary layout increases label crowding".into());
    }
    Ok(plan)
}

/// The delimiter is part of the match: 1:1 must never match a 1:10 trial.
fn scale_trial_reason<'a>(trial: &'a str, size: &str, scale: &str) -> Option<&'a str> {
    let tail = trial.strip_prefix(&format!("{size} at {scale}"))?;
    tail.strip_prefix(": ").or_else(|| {
        tail.strip_prefix(" (")?
            .split_once("): ")
            .map(|(_, reason)| reason)
    })
}

fn refused_annotation(name: &str, count: usize) -> String {
    match name {
        "annotation_off_sheet" => format!(
            "{count} annotation{} would fall off the sheet",
            if count == 1 { "" } else { "s" }
        ),
        "leader_hidden_crossing" => "a leader would cross hidden geometry".into(),
        "leader_ink_run" => "a leader would run along another annotation".into(),
        "leader_on_extension" => "a leader would run along an extension line".into(),
        "dimension_line_at_note" => "a dimension line would cross the notes".into(),
        _ => crate::finding::explanation(name)
            .unwrap_or("The annotations would not remain readable and complete")
            .trim_end_matches('.')
            .to_string(),
    }
}

fn annotation_scale_limit(name: &str) -> bool {
    matches!(
        name,
        "annotation_overlap"
            | "annotation_ink_overlap"
            | "datum_symbol_overlap"
            | "annotation_leader_crossing"
            | "annotation_off_sheet"
            | "annotation_outside_area"
            | "annotation_over_title_block"
            | "annotation_over_view"
            | "annotation_line_over_view"
            | "title_field_overflow"
            | "view_on_title_block"
            | "notes_not_placed"
            | "table_not_placed"
            | "table_dropped"
            | "balloon_dropped"
            | "callout_dropped"
            | "location_ref_dropped"
            | "off_axis_location_dropped"
            | "pmi_not_drawn"
            | "datum_not_identified"
            | "dimension_line_at_note"
    )
}

/// Summarise the diagnostics for the reader; the complete trace stays in the basis.
fn scale_refusal_reason(raw: &str) -> Option<String> {
    // A later paper-count retry can repeat the same refusal with this trace-only
    // suffix. It is not a second reason for refusing the scale.
    let raw = raw.split(" [sheet limit ").next().unwrap_or(raw);
    if raw.starts_with("not planned:")
        || raw.starts_with("banded pre-filter:")
        || raw.starts_with("valid and complete")
        || raw.starts_with("base retained")
        || raw == "automatic baseline reused"
    {
        return None;
    }
    let mut reasons = Vec::new();
    let codes = raw
        .find('{')
        .and_then(|start| {
            let end = raw[start..].find('}')? + start;
            serde_json::from_str::<std::collections::BTreeMap<String, usize>>(&raw[start..=end])
                .ok()
        })
        .or_else(|| {
            raw.find('[').and_then(|start| {
                let end = raw[start..].find(']')? + start;
                raw[start + 1..end]
                    .split(", ")
                    .map(|item| {
                        let (name, count) = item.split_once(": ")?;
                        Some((name.to_string(), count.parse::<usize>().ok()?))
                    })
                    .collect::<Option<std::collections::BTreeMap<_, _>>>()
            })
        });
    if let Some(codes) = codes {
        reasons.extend(
            codes
                .into_iter()
                .filter(|(name, n)| *n > 0 && annotation_scale_limit(name))
                .map(|(name, n)| refused_annotation(&name, n)),
        );
        for (suffix, label) in [
            (" space drops", "required annotation"),
            (" undrawn GD&T", "GD&T annotation"),
        ] {
            if let Some(n) = raw.find(suffix).and_then(|at| {
                raw[..at]
                    .split_whitespace()
                    .next_back()?
                    .parse::<usize>()
                    .ok()
            }) && n > 0
            {
                reasons.push(format!(
                    "{n} {label}{} could not be placed",
                    if n == 1 { "" } else { "s" }
                ));
            }
        }
    }
    if reasons.is_empty() {
        let reason = raw
            .strip_prefix("refused at ")
            .and_then(|s| s.split_once(": ").map(|(_, why)| why))
            .unwrap_or(raw);
        let reason = reason.split(" (").next().unwrap_or(reason);
        if let Some(codes) =
            reason.strip_prefix("unreadable ink, required losses or unreadable scale: new ")
        {
            reasons.extend(
                codes
                    .split(", ")
                    .filter(|name| annotation_scale_limit(name))
                    .map(|name| refused_annotation(name, 1)),
            );
        } else if reason.starts_with("hard rejected: annotation ink leaves the drawable frame") {
            reasons.push("annotations would leave the drawable area".into());
        } else if reason == "required items not carried" || reason == "new dropped items" {
            reasons.push("required annotations would be left undrawn".into());
        } else if reason == "more undrawn GD&T" {
            reasons.push("required GD&T annotations would be left undrawn".into());
        }
    }
    reasons.dedup();
    (!reasons.is_empty()).then(|| reasons.join("; "))
}

/// Explain larger same-paper scales refused for annotations, regardless of PMI source.
/// Geometric bounds, conservative lane estimates and leader-growth refusals stay in the basis.
fn note_scale_limits(plan: &mut Plan, trace: &[String]) {
    let mut refusals = Vec::new();
    for scale in plan
        .spec
        .scales()
        .iter()
        .filter(|s| **s > plan.sheet.scale_factor + 1e-9)
    {
        let name = model::scale_name(*scale);
        let mut reasons = Vec::new();
        for raw in trace
            .iter()
            .filter_map(|trial| scale_trial_reason(trial, &plan.sheet.size, &name))
        {
            if let Some(reason) = scale_refusal_reason(raw)
                && !reasons.contains(&reason)
            {
                reasons.push(reason);
            }
        }
        if !reasons.is_empty() {
            refusals.push(format!(
                "{} at {name} was not used: {}.",
                plan.sheet.size,
                reasons.join("; ")
            ));
        }
    }
    plan.problems
        .retain(|p| p.code != "automatic_scale_limited");
    if !refusals.is_empty() {
        plan.problems.push(model::Problem {
            id: "p:automatic_scale_limited:sheet".into(),
            code: "automatic_scale_limited".into(),
            severity: "info".into(),
            message: format!(
                "Automatic scale kept at {} on {}. {}",
                plan.sheet.scale,
                plan.sheet.size,
                refusals.join(" ")
            ),
            subjects: vec!["sheet".into()],
            ..Default::default()
        });
    }
}

/// Retain the ordinary paper-policy result once maximisation reaches it.
/// Existing recovery findings remain; an advisory explains refused larger scales.
fn retained_base(
    analysis: &Analysis,
    baseline: Plan,
    mut selected: Plan,
    mut candidates: Vec<Candidate>,
    mut scales: Vec<String>,
    mut trace: Vec<String>,
) -> Result<Plan, Invalid> {
    trace.push(format!(
        "{} at {} ({:?}): base retained without a replacement",
        baseline.sheet.size, baseline.sheet.scale, baseline.sheet.dimension_spacing
    ));
    model::finish_selected(analysis, &mut selected);
    let count = 1 + baseline.sheets.len();
    let mut candidate = baseline
        .sheet_candidates
        .last()
        .cloned()
        .unwrap_or(Candidate {
            size: baseline.sheet.size.clone(),
            preferred_max_size: String::new(),
            preferred_max_sheets: 0,
            max: count,
            outcome: "base retained".into(),
            kind: None,
            scales: Vec::new(),
        });
    if !scales.contains(&baseline.sheet.scale) {
        scales.push(baseline.sheet.scale.clone());
    }
    candidate.scales = scales;
    candidate.size = baseline.sheet.size.clone();
    candidate.max = count;
    candidates.push(candidate);
    selected.sheet.basis += &format!(
        "; largest-clean-scale search preferred scale trials: {}; initial automatic reference {} at {}; base drawing retained",
        trace.join("; "),
        baseline.sheet.size,
        baseline.sheet.scale
    );
    for candidate in &mut candidates {
        candidate.preferred_max_size = cap(&selected.spec).to_string();
        candidate.preferred_max_sheets = preferred_sheets(&selected.spec);
    }
    // A genuinely clean retained summary still names the refused larger scales.
    // Existing non-clean recovery diagnoses are preserved byte for byte.
    if model::findings(&selected).clean() {
        for p in selected.problems.iter_mut().filter(|p| {
            p.code == "layout_recovery_exhausted"
                && p.severity == "info"
                && p.message.contains("no alternative")
        }) {
            p.message += &format!(" Largest-clean-scale search tried: {}.", trace.join("; "));
        }
    }
    selected.sheet_candidates = candidates;
    selected_trial_basis(&mut selected);
    note_scale_limits(&mut selected, &trace);
    Ok(selected)
}

/// Whether a trial lacks room: clipping, hard layout findings or space drops, and on a single
/// default A4 a conflict with the frame.
fn lacks_room(fit: &Analysis, plan: &Plan, default_paper: bool) -> bool {
    let findings = model::findings(plan);
    (default_paper && !frame_conflicts(plan).is_empty())
        || findings.hard > 0
        || findings.dropped > 0
        || plan
            .problems
            .iter()
            .any(|p| crate::hole_table::DROPS.contains(&p.code.as_str()))
        || !sheet_fit::inside_frames(fit, plan)
}

/// What a drawing's basis says when its height ladder is reserved at lane pitch
/// ([`lane_attempt`]). A replay at that drawing's sheet and scale reads it ([`replayed_pair`]).
pub(crate) const LANE_LADDER: &str = "height ladder reserved at lane pitch";

/// Whether a drawing at a given sheet and scale earns a second attempt ([`lane_attempt`]): it
/// lacks room, and the planner's own doubt of the pair (`page_fit_uncertain`) still stands.
pub(crate) fn doubted_without_room(fit: &Analysis, plan: &Plan, default_paper: bool) -> bool {
    lacks_room(fit, plan, default_paper)
        && plan.problems.iter().any(|p| p.code == "page_fit_uncertain")
}

/// The second attempt at a sheet and scale whose drawing is [`doubted_without_room`]: *again*
/// plans it with the height ladder at lane pitch ([`crate::planning::lane_ladder`]). That
/// drawing is taken only where it has the room the reservation is for: nothing clipped, hard
/// or dropped, and no annotation past the area reserved for its view. Its basis says so
/// ([`LANE_LADDER`]), which is how a later replay at its sheet and scale draws it again. The
/// attempt is a trial ([`crate::planning::lane_trial`]): where its sizing finds the lane-pitch
/// ladder no more room than the slots, the planner stops there rather than draw the first
/// attempt again.
pub(crate) fn lane_attempt(
    fit: &Analysis,
    default_paper: bool,
    again: impl FnOnce() -> Result<Plan, Invalid>,
) -> Option<Plan> {
    crate::planning::lane_trial(|| crate::planning::lane_ladder(again))
        .ok()
        .filter(|p| {
            !lacks_room(fit, p, default_paper)
                && !p
                    .problems
                    .iter()
                    .any(|q| q.code == "annotation_outside_area")
        })
        .map(|mut p| {
            p.sheet.basis += "; ";
            p.sheet.basis += LANE_LADDER;
            p
        })
}

/// A replay at the canonical drawing's sheet and scale, with the height ladder that drawing
/// was selected with.
fn replayed_pair<T>(canonical: &Plan, run: impl FnOnce() -> T) -> T {
    let run = || crate::planning::fixed_pair(run);
    if canonical.sheet.basis.contains(LANE_LADDER) {
        crate::planning::lane_ladder(run)
    } else {
        run()
    }
}

/// Whether compact lanes could cure a cramped normal-spacing trial. Not when a view's own
/// outline is larger than the frame, nor when the annotated views span more than the frame
/// by more than compact lanes could save across all of them; not when its hard findings and
/// drops are not a lack of room for dimension lanes.
fn compact_may_help(analysis: &Analysis, plan: &Plan) -> bool {
    let page = plan.sheet.page;
    let frame = [
        layout::margin(),
        layout::margin(),
        page[0] - layout::margin(),
        page[1] - layout::margin(),
    ];
    // Dense PMI's settled normal bands are better evidence than the seed's
    // empty reservations. If even their compact bound fails, do not lower it again.
    if !plan.gdt.is_empty()
        && Estimate::new(analysis, plan)
            .compact_bound(analysis, plan)
            .shortfall(&plan.sheet.size, 1, plan.sheet.scale_factor)
            .is_some()
    {
        return false;
    }
    if !sheet_fit::inside_frames(analysis, plan) {
        let outlines = sheet_fit::footprints(analysis, plan);
        let bands = crate::view_gutters::bands(analysis, plan);
        let mut ink = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        let mut saving = [0.0; 2];
        for ((view, outline), band) in plan.views.iter().zip(outlines).zip(bands) {
            if view.id == "v:iso" {
                continue;
            }
            // Packing moves views; only a view larger than the frame cannot fit.
            if (0..2).any(|k| outline[k + 2] - outline[k] > frame[k + 2] - frame[k] + 1e-6) {
                return false;
            }
            // Sections and details are movable auxiliary blocks, not an
            // immutable continuation of the principal projection row. Their
            // old off-sheet origins cannot rule out compact principal lanes.
            if view.cut.is_some() || view.detail.is_some() {
                continue;
            }
            for k in 0..2 {
                ink[k] = ink[k].min(band[k]);
                ink[k + 2] = ink[k + 2].max(band[k + 2]);
                saving[k] += compact_savings(plan, &view.id, outline)[k];
            }
        }
        // The annotated views' total extent beyond the frame's span, against the most that
        // compact lanes could save across every view.
        return (0..2).all(|k| ink[k + 2] - ink[k] - (frame[k + 2] - frame[k]) <= saving[k] + 1e-6);
    }
    // Room the sheet lacks: space drops, the page-fit verdicts, and dimension ink pushed off
    // the sheet or onto the title block. Collisions between items (overlaps) are local
    // placement, which tighter lanes do not relieve.
    let dimensioned = |p: &model::Problem| p.subjects.iter().any(|s| s.starts_with("d:"));
    plan.problems
        .iter()
        .filter(|p| p.severity != "info")
        .any(|p| match p.code.as_str() {
            "page_fit_uncertain" | "views_do_not_fit" => true,
            "annotation_off_sheet" | "annotation_over_title_block" => dimensioned(p),
            code => crate::hole_table::DROPS.contains(&code),
        })
}

/// The most paper mm compact spacing can save across each axis of a view: per side, 3 mm on
/// the first line (or the empty corridor) and 1.5 mm per further stacked linear dimension.
fn compact_savings(plan: &Plan, view: &str, o: [f64; 4]) -> [f64; 2] {
    use crate::dims::{FIRST_COMPACT, FIRST_NORMAL, LANE_COMPACT, LANE_NORMAL};
    let side = |k: usize, sign: f64, edge: f64| {
        let mut at: Vec<f64> = plan
            .dimensions
            .iter()
            .filter(|d| d.view == view && d.kind == "linear")
            .filter_map(|d| d.placed.as_ref()?.lines.last().copied())
            .filter(|[a, b]| (a[k] - b[k]).abs() < 1e-6 && (a[1 - k] - b[1 - k]).abs() > 1.0)
            .map(|[a, _]| sign * (a[k] - edge))
            .filter(|d| *d > 0.5)
            .collect();
        at.sort_by(f64::total_cmp);
        at.dedup_by(|a, b| (*a - *b).abs() < 0.01);
        // Every side keeps at least the first-line corridor (layout::dim_pad), 3 mm less
        // at compact spacing.
        (FIRST_NORMAL - FIRST_COMPACT)
            + at.len().saturating_sub(1) as f64 * (LANE_NORMAL - LANE_COMPACT)
    };
    // Vertical lines stack left and right (across x); horizontal ones below and above.
    [
        side(0, -1.0, o[0]) + side(0, 1.0, o[2]),
        side(1, -1.0, o[1]) + side(1, 1.0, o[3]),
    ]
}

/// Live, unpinned automatic choices are already finished and quality-checked.
/// Explicit controls and historical routing templates keep their existing finishing path.
pub(crate) fn finishes_selection(spec: &Spec) -> bool {
    automatic(spec) && !crate::placement_intent::has_pins(spec) && !crate::nominal::comparison()
}

fn selected_trial_basis(plan: &mut Plan) {
    plan.sheet.basis = format!(
        "selected {} {} fill {:.1}% ({} annotation conflicts); {}",
        plan.sheet.size,
        plan.sheet.scale,
        plan.sheet.fill * 100.,
        model::ink_findings(plan),
        plan.sheet.basis
    );
}

// A tolerance edits annotation ink, not the canonical paper/scale inputs.
// Derive the same reference statelessly too, so saved Specs and Session replays agree.
fn annotation_only_tolerance(spec: &Spec) -> bool {
    spec.dimensions.values().any(|d| d.tolerance.is_some())
        // An authored measurement changes the geometric inventory, even when
        // the same transaction also gives it a tolerance.
        && !spec.dimensions.values().any(|d| d.kind.is_some() || d.between.is_some())
}

// Compare the finished ink, including collisions that a forced replay can
// leave unreported until publication. A shared pre-existing warning is inherited.
fn new_tolerance_warnings(analysis: &Analysis, plan: &Plan, reference: &Plan) -> BTreeSet<String> {
    let warnings = |p: &Plan| {
        p.problems
            .iter()
            .cloned()
            .chain(crate::dims::recheck(analysis, p))
            .chain(crate::dims::contacts::fixed_stroke_contacts(p))
            .filter(|p| matches!(p.severity.as_str(), "warning" | "error"))
            .map(|p| (problem_key(&p), p.severity))
            .collect::<BTreeSet<_>>()
    };
    let inherited = warnings(reference);
    let mut new: BTreeSet<_> = warnings(plan)
        .difference(&inherited)
        .map(|((code, _), _)| code.clone())
        .collect();
    if !model::finished_items_fit(analysis, plan) && model::finished_items_fit(analysis, reference)
    {
        new.insert("page_fit_uncertain".into());
    }
    new
}

fn tolerance_reference(spec: &Spec) -> Option<Spec> {
    if !annotation_only_tolerance(spec) {
        return None;
    }
    let mut base = spec.clone();
    base.dimensions.retain(|_, d| {
        if d.tolerance.take().is_some() {
            *d != model::DimensionSpec::default()
        } else {
            true
        }
    });
    Some(base)
}

fn automatic(spec: &Spec) -> bool {
    spec.sheet.size.is_none() && spec.sheet.scale.is_none()
}

fn pinned(analysis: &Analysis, spec: &Spec) -> Result<Plan, Invalid> {
    // Offsets belong to the unpinned drawing's frame. A drag may clear a
    // rejected candidate's crossing, but must not change paper and its origin.
    // Select that canonical frame first, then replay the existing fixed-pair R5
    // machinery; there is no new search or placement repair for pins.
    let mut base = model::pin_base(spec);
    base.sheets = spec.sheets.clone();
    // An already published view is a no-op name in the pin reference. Keeping
    // that name can select a different automatic composition and lose its
    // schedule before the pinned trial even starts (#127's expanded radii).
    let mut canonical = if !base.views.is_empty() {
        let mut unnamed = base.clone();
        unnamed.views.clear();
        unnamed.views.keep_sections_from(&spec.views);
        unnamed.views.keep_pictorials_from(&spec.views);
        let published = select(analysis, &unnamed)?;
        if base
            .views
            .keys()
            .all(|name| published.views.iter().any(|v| v.id == format!("v:{name}")))
        {
            base = unnamed;
            published
        } else {
            select(analysis, &base)?
        }
    } else {
        select(analysis, &base)?
    };
    if spec.sheet.references != Some(true)
        && spec.dimensions.iter().any(|(id, d)| {
            d.place.as_ref().is_some_and(|p| p.pinned)
                && canonical.omitted.iter().any(|o| {
                    &o.id == id
                        && o.basis
                            .contains("other stated dimensions determine this interval")
                })
        })
    {
        // A pinned reference retains the drawing it came from, including its
        // paper choice with reference ink enabled (as model's pin replay does).
        base.sheet.references = Some(true);
        canonical = select(analysis, &base)?;
    }
    // Replay with the spacing the canonical drawing was selected with, which may be the
    // automatic compact fallback.
    let compact = canonical.sheet.dimension_spacing == model::DimensionSpacing::Compact;
    crate::dims::with_compact(compact, || replay_pins(analysis, spec, &base, canonical))
}

fn replay_pins(
    analysis: &Analysis,
    spec: &Spec,
    base: &Spec,
    canonical: Plan,
) -> Result<Plan, Invalid> {
    let count = 1 + canonical.sheets.len();
    let migrated = model::migrate(spec, analysis)?;
    let intent = crate::recognition_corrections::canonical(analysis, &migrated)?.into_owned();
    // The unpinned automatic baseline is already memoised by canonical selection.
    // Keep its ordinary pin replay when no forced paper was selected; a fixed-pair
    // replay can have a different nominal presentation even at the same scale.
    let raw = model::plan_automatic(analysis, base)?;
    // The drawing the unpinned request finally shows, after the selected drawing's own
    // route repair (plan_recovered's callout_routes::finish). Reported callout offsets
    // are measured on it, so an offset at its automatic bend is a bare pin.
    let mut held = canonical.clone();
    let areas = if finishes_selection(base) {
        // Automatic selection already publishes its finished ink. Repeating the
        // nominal and attachment passes changes the anchor a bare pin holds.
        held.views.iter().map(|v| v.area).collect::<Vec<_>>()
    } else {
        model::finish_nominal_plan(analysis, base, &mut held);
        let effective = crate::spec_gdt::effective(analysis, &held.spec)?;
        crate::dims::callout_routes::prefer_interior(effective.as_ref(), base, &mut held, None);
        crate::dims::finish_openings(effective.as_ref(), base, &mut held);
        crate::dims::callout_routes::finish(effective.as_ref(), base, &mut held);
        let areas: Vec<_> = held.views.iter().map(|v| v.area).collect();
        crate::dims::hole_marks::attach(effective.as_ref(), base, &mut held);
        crate::dims::size_datums::attach(effective.as_ref(), base, &mut held);
        if crate::dims::openings_need_settling(&held) {
            crate::dims::finish_attached_openings(effective.as_ref(), base, &mut held);
            crate::dims::hole_marks::attach(effective.as_ref(), base, &mut held);
            crate::dims::size_datums::attach(effective.as_ref(), base, &mut held);
            crate::dims::finish_attached_openings(effective.as_ref(), base, &mut held);
            crate::dims::callout_routes::finish_frames(effective.as_ref(), base, &mut held);
        }
        crate::dims::gdt::cited_undrawn(&mut held);
        areas
    };
    // A replay lowers and attaches its glyphs again. Reserve their original
    // areas, rather than feeding attachment-grown strips back into lowering.
    let mut reference = held.clone();
    for (view, area) in reference.views.iter_mut().zip(areas) {
        view.area = area;
    }
    crate::planning::with_pin_reference(reference, || {
        let mut plan = if only_bare_pins(&intent, base, &held) {
            // A bare pin holds the selected finished ink, including peers on every
            // physical page. Re-solving sheet 1 would create a different pin origin.
            held.spec = intent.clone();
            for d in &mut held.dimensions {
                if intent
                    .dimensions
                    .get(&d.id)
                    .is_some_and(|d| d.place.is_some())
                {
                    d.default = false;
                    if !d.from_spec.iter().any(|s| s == "place") {
                        d.from_spec.push("place".into());
                    }
                }
            }
            for g in &mut held.gdt {
                if intent
                    .annotations
                    .get(&g.id)
                    .is_some_and(|a| a.place.is_some())
                {
                    g.default = false;
                    if !g.from_spec.iter().any(|s| s == "place") {
                        g.from_spec.push("place".into());
                    }
                }
            }
            crate::placement_intent::finish(&mut held, analysis);
            held
        } else if canonical
            .views
            .iter()
            .any(|v| ["v:front", "v:plan", "v:side"].contains(&v.id.as_str()) && v.sheet > 1)
            || canonical
                .sheet
                .basis
                .contains(crate::sheets::WHOLE_VIEW_ALLOCATION)
        {
            // A whole-view allocation transported finished ink into its frames; pins
            // replay into the same frames rather than re-solving a forced layout.
            // The source is the drawing the allocation moved: the unpinned automatic drawing's
            // paper and scale. Pins that let the automatic planner settle on other paper
            // (where it may leave out a table the frames carry) are planned on that paper.
            let same = (canonical.sheet.scale == raw.sheet.scale)
                .then(|| model::plan_automatic(analysis, spec))
                .transpose()?
                .filter(|p| p.sheet.size == raw.sheet.size);
            let source = if let Some(same) = same {
                same
            } else {
                let mut wide = spec.clone();
                wide.sheet.size = Some(if canonical.sheet.scale == raw.sheet.scale {
                    raw.sheet.size.clone()
                } else {
                    "A0".into()
                });
                wide.sheet.scale = Some(canonical.sheet.scale.clone());
                wide.sheets.get_or_insert_with(Default::default).max =
                    Some(spec.sheets.as_ref().and_then(|s| s.max).unwrap_or(9));
                replayed_pair(&canonical, || model::plan_automatic(analysis, &wide))?
            };
            let mut plan =
            crate::sheets::replay_views(analysis, &source, &canonical).ok_or_else(|| Invalid {
                path: None,
                also: Vec::new(),
                message: "Pinned ink cannot fit in the retained annotated view frames; change its placement or remove the pin.".into(),
                choices: vec!["dimensions/<id>/place".into()],
            })?;
            reanchor_offsets(&mut plan, &canonical, &intent);
            plan
        } else if tolerance_reference(spec).is_none()
            && raw.sheet.size == canonical.sheet.size
            && raw.sheet.scale == canonical.sheet.scale
            && raw.sheets.len() == canonical.sheets.len()
            && raw.views.len() == canonical.views.len()
            && raw
                .views
                .iter()
                .zip(&canonical.views)
                .all(|(a, b)| a.id == b.id && (0..2).all(|k| (a.at[k] - b.at[k]).abs() < 1e-6))
        {
            model::plan_automatic(analysis, spec)?
        } else {
            let mut forced = intent.clone();
            forced.binding = spec.binding.clone();
            forced.sheet.size = Some(canonical.sheet.size.clone());
            forced.sheet.scale = Some(canonical.sheet.scale.clone());
            if count > 1 {
                forced.sheets.get_or_insert_with(Default::default).max = Some(count as u32);
            }
            // The canonical trial's own request (paper, scale and count) usually
            // reproduces its R5 allocation; keep it when every view keeps its page.
            let mut same = forced.clone();
            omit_absent_details(
                analysis,
                &mut same,
                &canonical,
                canonical.sheet.scale_factor,
            );
            let same = replayed_pair(&canonical, || model::plan_automatic(analysis, &same))?;
            // The same views on the same pages: pins may move frames within a page.
            let frames = |p: &Plan| {
                p.views
                    .iter()
                    .map(|v| (v.id.clone(), v.sheet))
                    .collect::<Vec<_>>()
            };
            if count > 1 && frames(&same) != frames(&canonical) {
                for view in canonical.views.iter().filter(|v| v.sheet > 1) {
                    forced
                        .views
                        .entry(view.id.trim_start_matches("v:").into())
                        .or_default()
                        .sheet = Some(view.sheet);
                }
                if let Some(table) = canonical.hole_table.as_ref().filter(|t| t.sheet > 1) {
                    // Invariant: The forced multi-sheet Spec was initialized with Some sheets before this branch.
                    forced.sheets.as_mut().unwrap().hole_table = Some(table.sheet);
                }
                for table in &mut forced.tables {
                    if let Some(placed) = canonical
                        .tables
                        .iter()
                        .find(|t| t.id == table.id && t.sheet > 1)
                    {
                        table.sheet = Some(placed.sheet);
                    }
                }
                omit_absent_details(
                    analysis,
                    &mut forced,
                    &canonical,
                    canonical.sheet.scale_factor,
                );
                replayed_pair(&canonical, || model::plan_automatic(analysis, &forced))?
            } else {
                same
            }
        };
        if annotation_only_tolerance(spec) && !crate::placement_intent::has_pins(spec) {
            // Tolerances change annotation ink, not view geometry. Transport the
            // edited ink back into the published frames before the final audit.
            if let Some(replayed) = crate::sheets::replay_views(analysis, &plan, &canonical) {
                plan = replayed;
            }
        }
        plan.spec = intent;
        // Replaying a cut into its canonical frame can leave the initial packing
        // estimate's warning behind. Judge its finished ink just as paper trials do.
        if (!spec.views.sections.is_empty()
            || spec.views.get(model::SECTION).is_some_and(|v| !v.omit))
            && plan.problems.iter().any(|p| p.code == "page_fit_uncertain")
            && model::finished_items_fit(analysis, &plan)
        {
            plan.problems.retain(|p| p.code != "page_fit_uncertain");
        }
        drop_internal_replan(&mut plan);
        for problem in canonical
            .problems
            .iter()
            .filter(|p| p.code == "sheet_preference_exceeded")
        {
            if !plan.problems.iter().any(|p| p.code == problem.code) {
                plan.problems.push(problem.clone());
            }
        }
        plan.status = crate::completeness::status(&plan.problems);
        plan.sheet.default = canonical.sheet.default;
        for sheet in &mut plan.sheets {
            sheet.default = canonical.sheet.default;
        }
        let reason = format!(
            "{}: canonical {count} sheet(s) at {} retained for {}",
            canonical.sheet.size,
            canonical.sheet.scale,
            if crate::placement_intent::has_pins(spec) {
                "placement pins"
            } else {
                "annotation edits"
            }
        );
        let reason = if annotation_only_tolerance(spec) && !crate::placement_intent::has_pins(spec)
        {
            plan.sheet.basis.push_str(&format!(
                "; retained annotation reference: {}",
                canonical.sheet.basis
            ));
            canonical
                .sheet_candidates
                .last()
                .map_or(reason, |c| c.outcome.clone())
        } else {
            reason
        };
        explain(&mut plan, canonical.sheet_candidates, &reason);
        Ok(plan)
    })
}

/// A callout offset is measured from the automatic leader tip of the drawing the author
/// saw. Ink transported from another layout keeps its own tip; move each offset callout
/// rigidly so its bend is that canonical tip plus the offset, and report that tip.
fn reanchor_offsets(plan: &mut Plan, canonical: &Plan, intent: &Spec) {
    for d in plan.dimensions.iter_mut().filter(|d| d.kind == "callout") {
        let Some(offset) = intent
            .dimensions
            .get(&d.id)
            .and_then(|s| s.place.as_ref())
            .and_then(|p| p.offset)
        else {
            continue;
        };
        let (Some((_, anchor)), Some(placed)) =
            (canonical.automatic_callout_tip(&d.id), d.placed.as_mut())
        else {
            continue;
        };
        let Some(bend) = placed.lines.first().map(|line| line[1]) else {
            continue;
        };
        let delta = [
            anchor[0] + offset[0] - bend[0],
            anchor[1] + offset[1] - bend[1],
        ];
        for q in placed.lines.iter_mut().chain(&mut placed.arrows).flatten() {
            crate::placement_intent::move_point(q, delta);
        }
        crate::placement_intent::move_point(&mut placed.label_at, delta);
        crate::placement_intent::move_box(&mut placed.label_box, delta);
        if let Some(tip) = canonical.callout_tips.get(&d.id) {
            plan.callout_tips.insert(d.id.clone(), tip.clone());
        }
    }
}

fn only_bare_pins(spec: &Spec, base: &Spec, canonical: &Plan) -> bool {
    let mut unpinned = spec.clone();
    for (id, dimension) in &mut unpinned.dimensions {
        if let Some(place) = &mut dimension.place
            && place.offset.is_some_and(|offset| {
                crate::placement_intent::automatic_offset(canonical, id, offset)
            })
        {
            place.offset = None;
        }
    }
    let mut pins = 0;
    for (id, place) in unpinned
        .dimensions
        .iter_mut()
        .map(|(id, d)| (id, &mut d.place))
        .chain(
            unpinned
                .annotations
                .iter_mut()
                .map(|(id, a)| (id, &mut a.place)),
        )
    {
        let Some(p) = place.as_ref() else { continue };
        // An empty editor placement carries no layout decision. Keep the
        // published peers just as for an absent placement, even beside a pin.
        if *p == Default::default() {
            *place = None;
            continue;
        }
        if !crate::placement_intent::automatic_pin(p) {
            return false;
        }
        // A removed revision item must pass through ordinary lowering so its
        // inactive-entry diagnostic and removal remedy are retained.
        let Some(carrier) = crate::placement_intent::carrier(canonical, id) else {
            return false;
        };
        if let Some(view) = p.view.as_deref() {
            // A matching carrier is an anchor hint. A different or invalid
            // carrier must go through normal placement and validation.
            if carrier.strip_prefix("v:") != Some(view) {
                return false;
            }
        }
        pins += 1;
        *place = None;
    }
    if pins == 0 {
        return false;
    }
    unpinned.dimensions.retain(|_, d| *d != Default::default());
    unpinned.annotations.retain(|_, a| *a != Default::default());
    // Binding and schema migration are metadata, not additional author decisions.
    unpinned.binding.clone_from(&base.binding);
    unpinned.schema.clone_from(&base.schema);
    unpinned == *base
}

fn omit_absent_details(analysis: &Analysis, forced: &mut Spec, baseline: &Plan, scale: f64) {
    for (name, detail) in crate::detail::requests(analysis, forced, scale) {
        if !detail.authored
            && !baseline
                .views
                .iter()
                .any(|v| v.id == format!("v:{name}") && v.detail.is_some())
        {
            forced.views.entry(name).or_default().omit = true;
        }
    }
}

fn explain(plan: &mut Plan, mut candidates: Vec<Candidate>, reason: &str) {
    let maximum = cap(&plan.spec).to_string();
    for candidate in &mut candidates {
        candidate.preferred_max_size = maximum.clone();
        candidate.preferred_max_sheets = preferred_sheets(&plan.spec);
    }
    let attempts = candidates
        .iter()
        .map(|c| {
            format!(
                "{} up to {} sheet(s), scales [{}]: {}",
                c.size,
                c.max,
                c.scales.join(", "),
                c.outcome
            )
        })
        .collect::<Vec<_>>()
        .join("; ");
    plan.sheet.basis = format!(
        "{}; sheet/preferred_max_size {maximum}, sheet/preferred_max_sheets {}; sheet choice: {reason}; {attempts}",
        plan.sheet.basis,
        preferred_sheets(&plan.spec)
    );
    plan.sheet_candidates = candidates;
}

/// *a* without its hexagonal recesses, for the sheet choices recorded before they were located
/// and the through ones called out (#661).
#[cfg(test)]
fn without_hexagons(mut a: Analysis) -> Analysis {
    let n = a.features.len();
    a.features.retain(|f| {
        f.parameters
            .get("classification")
            .and_then(|c| c.get("section_shape"))
            .and_then(serde_json::Value::as_str)
            != Some("hexagonal")
    });
    assert!(a.features.len() < n, "the part has a hexagon");
    a
}

#[cfg(test)]
mod tests {
    #[test]
    fn scale_limit_trace_requires_the_complete_scale_and_delimiter() {
        for (scale, other) in [("1:1", "1:10"), ("1:5", "1:50"), ("1:2", "1:20")] {
            for (suffix, reason) in [
                (": not planned: no room", "not planned: no room"),
                (" (Normal): no room", "no room"),
            ] {
                assert_eq!(
                    scale_trial_reason(&format!("A4 at {scale}{suffix}"), "A4", scale),
                    Some(reason)
                );
                assert!(
                    scale_trial_reason(&format!("A4 at {other}{suffix}"), "A4", scale).is_none()
                );
            }
        }
    }

    #[test]
    fn scale_refusal_ignores_sheet_limit_retry_metadata() {
        let reason =
            "refused at 2:1: required items not carried (0 hard, 2 drops; location_ref_dropped)";
        let expected = Some("required annotations would be left undrawn".to_string());
        assert_eq!(scale_refusal_reason(reason), expected);
        assert_eq!(
            scale_refusal_reason(&format!("{reason} [sheet limit 2]")),
            expected
        );
    }

    #[test]
    fn scale_refusals_require_annotation_evidence() {
        for raw in [
            "not planned: the front view with its annotation bands needs at least 533 × 299 mm at 10:1; A4 drawable area is 271 × 184 mm",
            "banded pre-filter: aligned front and plan views need at least 191 mm high at 2:1; A4 drawable area is 271 × 184 mm",
            "hard rejected: view geometry leaves the drawable frame at 2:1",
            "hard rejected: view geometry or annotation ink leaves the drawable frame at 2:1",
            "rejected: 1 hard findings {\"views_do_not_fit\": 1}, 0 space drops, 0 undrawn GD&T; finished footprints fit false",
            "refused at 2:1: a callout's leader doubles beyond the displaced drawing (0 hard, 0 drops; annotation_leader_crossing)",
            "refused at 2:1: unreadable ink, required losses or unreadable scale: new leader_hidden_crossing, legibility_floor_breached (0 hard, 0 drops)",
            "final presentation refused: no candidate",
        ] {
            assert_eq!(scale_refusal_reason(raw), None, "{raw}");
        }
        for (raw, expected) in [
            (
                "hard rejected: annotation ink leaves the drawable frame at 2:1",
                "annotations would leave the drawable area",
            ),
            (
                "refused at 2:1: required items not carried (0 hard, 2 drops)",
                "required annotations would be left undrawn",
            ),
            (
                "rejected: 0 hard findings {}, 2 space drops, 1 undrawn GD&T; finished footprints fit true",
                "2 required annotations could not be placed; 1 GD&T annotation could not be placed",
            ),
            (
                "refused at 2:1: unreadable ink, required losses or unreadable scale: new dimension_line_at_note (0 hard, 0 drops)",
                "a dimension line would cross the notes",
            ),
        ] {
            assert_eq!(
                scale_refusal_reason(raw).as_deref(),
                Some(expected),
                "{raw}"
            );
        }
        for code in [
            "notes_not_placed",
            "pmi_not_drawn",
            "annotation_over_title_block",
            "title_field_overflow",
            "view_on_title_block",
        ] {
            let raw = format!(
                "rejected before final repair: hard findings {{\"{code}\": 1}}; 0 space drops; 0 undrawn GD&T"
            );
            assert_eq!(
                scale_refusal_reason(&raw),
                Some(refused_annotation(code, 1)),
                "{raw}"
            );
        }
    }

    #[test]
    fn clipped_views_and_clipped_annotations_have_distinct_refusal_evidence() {
        let a = fixture();
        let mut p = model::plan_escalated(&a, &Spec::default()).unwrap();
        assert!(sheet_fit::inside_frames(&a, &p));
        let d = p
            .dimensions
            .iter_mut()
            .find_map(|d| d.placed.as_mut())
            .unwrap();
        d.label_box[0] = -20.0;
        assert!(!sheet_fit::inside_frames(&a, &p));
        assert_eq!(
            frame_refusal(&a, &p),
            "annotation ink leaves the drawable frame"
        );
        let outline = sheet_fit::footprints(&a, &p)[0];
        let frame_edge = layout::margin() + crate::output::layer_styles()[0].1.width / 2.0;
        p.views[0].at[0] += frame_edge - outline[0];
        assert_eq!(
            frame_refusal(&a, &p),
            "annotation ink leaves the drawable frame",
            "a view exactly at the permitted outline-stroke boundary still fits"
        );
        p.views[0].at[0] = -1000.0;
        assert_eq!(
            frame_refusal(&a, &p),
            "view geometry leaves the drawable frame"
        );
    }

    #[test]
    fn scale_limits_explain_real_larger_refusals_without_pmi_or_raw_diagnostics() {
        let a = fixture();
        assert!(a.pmi.is_none());
        let mut p = model::plan_escalated(&a, &Spec::default()).unwrap();
        p.sheet.size = "A4".into();
        p.sheet.scale = "1:1".into();
        p.sheet.scale_factor = 1.;
        let traces = vec![
            "A4 at 2:1 (Normal): rejected before final repair: hard findings {\"annotation_off_sheet\": 3}; 0 space drops; 0 undrawn GD&T".into(),
            "A4 at 2:1 (Compact): 3 hard layout findings [annotation_off_sheet: 3]".into(),
            "A4 at 1:10: not planned: below the readable scale".into(),
            "A3 at 5:1 (Normal): 1 hard layout finding [notes_not_placed: 1]".into(),
        ];
        p.sheet.basis = traces.join("; ");
        let basis = p.sheet.basis.clone();
        note_scale_limits(&mut p, &traces);
        let limits: Vec<_> = p
            .problems
            .iter()
            .filter(|q| q.code == "automatic_scale_limited")
            .collect();
        assert_eq!(limits.len(), 1);
        assert_eq!(
            limits[0].message,
            "Automatic scale kept at 1:1 on A4. A4 at 2:1 was not used: 3 annotations would fall off the sheet."
        );
        assert_eq!(p.sheet.basis, basis, "full diagnostics remain in the basis");
        note_scale_limits(&mut p, &traces[2..]);
        assert!(
            !p.problems
                .iter()
                .any(|q| q.code == "automatic_scale_limited"),
            "a smaller refusal must not produce an advisory"
        );
        note_scale_limits(
            &mut p,
            &["A4 at 2:1 (Normal): valid and complete; usable".into()],
        );
        assert!(
            !p.problems
                .iter()
                .any(|q| q.code == "automatic_scale_limited")
        );
    }

    #[test]
    fn a_fitting_auxiliary_repack_does_not_earn_an_unreadable_reduction() {
        let Some(a) = corpus("mfcadpp/10224.step") else {
            return;
        };
        let spec:Spec=serde_json::from_value(json!({"sheet":{"size":"A4","scale":"1:1","dimension_spacing":"compact"},"sheets":{"max":1}})).unwrap();
        crate::planning::with(&a, || {
            let before = crate::planning::fixed_pair(|| model::plan_automatic(&a, &spec)).unwrap();
            assert!(!model::finished_items_fit(&a, &before));
            let after = crate::sheets::reflow_outside_auxiliaries(&a, &before)
                .expect("A4 1:1 has room when its off-sheet section is packed into vacant paper");
            assert!(model::finished_items_fit(&a, &after));
            assert!(model::carries_required(&before, &after));
            assert_eq!(after.sheet.scale, "1:1");
            assert!(after.sheets.is_empty());
            assert_eq!(after.views.len(), before.views.len());
            let base = model::plan_recovered(&a, &Spec::default()).unwrap();
            assert_eq!(
                (base.sheet.size.as_str(), base.sheet.scale.as_str()),
                ("A3", "2:1")
            );
            let refusal = minimum_reduction_opening(&a, &after, &base).unwrap_err();
            assert_eq!(
                refusal,
                "reduction refused: dimensioned boss f:boss:f25 is 1.296 paper mm, below 1.5 mm"
            );
        });
    }

    use super::*;
    use serde_json::json;
    use std::path::Path;

    fn preferred_scales_descend(c: &Candidate) -> bool {
        let indices: Option<Vec<_>> = c
            .scales
            .iter()
            .map(|name| {
                layout::SCALES
                    .iter()
                    .position(|s| model::scale_name(*s) == *name)
            })
            .collect();
        indices.is_some_and(|indices| indices.windows(2).all(|pair| pair[0] < pair[1]))
    }

    fn fixture() -> Analysis {
        model::analyse_native(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/parts/prismatic.step"),
        )
        .unwrap()
        .1
    }

    #[test]
    fn a_smaller_scale_replaces_a_drawing_only_where_the_fill_rule_prefers_it() {
        let a = fixture();
        let p = model::plan_recovered(&a, &Spec::default()).unwrap();
        let drawn = |width: f64, scale: f64, fill: f64| {
            let mut p = p.clone();
            p.sheet.page[0] = width;
            p.sheet.scale_factor = scale;
            p.sheet.fill = fill;
            p
        };
        for (a3, a4, replaced) in [
            // A3 inside the target band of 60 to 85%, A4 below it: the A3 stays.
            (0.60, 0.14, false),
            (0.60, 0.599, false),
            (0.85, 0.14, false),
            // Both inside: the larger scale.
            (0.61, 0.84, false),
            // A3 outside the band: the smaller sheet (maintainer, 2026-11-14).
            (0.599, 0.14, true),
            (0.851, 0.14, true),
            // Only A4 inside.
            (0.599, 0.60, true),
        ] {
            let (base, small) = (drawn(420.0, 1.0, a3), drawn(297.0, 0.2, a4));
            assert_eq!(
                reduction_fills(&a, &small, &base).is_ok(),
                replaced,
                "A3 {a3}, A4 {a4}"
            );
        }
        // At the same scale the smaller paper is no reduction.
        assert!(reduction_fills(&a, &drawn(297.0, 1.0, 0.14), &drawn(420.0, 1.0, 0.7)).is_ok());
    }

    /// The narrowed drawing's gate (#586): readability warnings of a kind the base drawing was
    /// accepted with do not refuse its smaller paper; a hard finding, a loss or a warning the
    /// base did not report still does.
    #[test]
    fn narrowed_gate_lets_accepted_readability_warnings_through() {
        let a = fixture();
        let mut base = model::plan_recovered(&a, &Spec::default()).unwrap();
        let problem = |code: &str, severity: &str| model::Problem {
            code: code.into(),
            severity: severity.into(),
            ..Default::default()
        };
        let along = || problem("leader_along_centreline", "warning");
        base.problems = vec![along(), along(), problem("location_ref_dropped", "warning")];
        assert_eq!(model::findings(&base).hard, 0);
        let with = |extra: Vec<model::Problem>| {
            let mut plan = base.clone();
            plan.problems.extend(extra);
            plan
        };
        // The same warnings, or one more of a kind the base already reports, keep the drawing.
        assert!(keeps_narrowed(&with(vec![]), &base));
        assert!(keeps_narrowed(&with(vec![along()]), &base));
        // A hard finding of the readability class cannot be traded for another hard finding:
        // the base's overlap gone and a second `page_fit_uncertain` keeps the hard total equal,
        // and still refuses the narrowed drawing.
        let mut hard_base = base.clone();
        hard_base
            .problems
            .push(problem("page_fit_uncertain", "warning"));
        hard_base
            .problems
            .push(problem("annotation_overlap", "warning"));
        let mut traded = base.clone();
        traded
            .problems
            .push(problem("page_fit_uncertain", "warning"));
        traded
            .problems
            .push(problem("page_fit_uncertain", "warning"));
        assert_eq!(
            model::findings(&traded).hard,
            model::findings(&hard_base).hard
        );
        assert!(!keeps_narrowed(&traded, &hard_base));
        // A second auxiliary view left undrawn is a loss, even where the base left one undrawn.
        let mut aux_base = base.clone();
        aux_base
            .problems
            .push(problem("auxiliary_unplaceable", "warning"));
        let mut aux = aux_base.clone();
        aux.problems
            .push(problem("auxiliary_unplaceable", "warning"));
        assert!(!keeps_narrowed(&aux, &aux_base));
        // A hard finding, a second loss or a warning the base never reported refuse it.
        for extra in [
            problem("annotation_ink_overlap", "warning"),
            problem("location_ref_dropped", "warning"),
            problem("leader_to_hidden_edge", "warning"),
        ] {
            let code = extra.code.clone();
            assert!(
                !keeps_narrowed(&with(vec![along(), extra]), &base),
                "{code}"
            );
        }
    }

    fn corpus(file: &str) -> Option<Analysis> {
        let root = std::env::var_os("DRAFTWRIGHT_CORPUS")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                std::path::PathBuf::from(std::env::var_os("HOME").unwrap())
                    .join("repos/quiddity/tests/corpus")
            });
        if !root.is_dir() {
            assert_ne!(
                std::env::var("DRAFTWRIGHT_CORPUS_REQUIRED").as_deref(),
                Ok("1")
            );
            return None;
        }
        Some(model::analyse_native(&root.join(file)).unwrap().1)
    }

    /// Linear dimension lines beyond each view's outline, per view and side: the first line's
    /// distance from the outline, the gaps between neighbouring parallel lines (paper mm,
    /// rounded to 0.01), and the least clearance from a label's box to another parallel line
    /// it spans on that side.
    fn lane_gaps(analysis: &Analysis, plan: &Plan) -> (Vec<f64>, Vec<f64>, f64) {
        let round = |v: f64| (v * 100.0).round() / 100.0;
        let (mut firsts, mut pitches, mut clear) = (Vec::new(), Vec::new(), f64::INFINITY);
        for (view, o) in plan.views.iter().zip(sheet_fit::footprints(analysis, plan)) {
            // The line's constant coordinate, the outward sign and the outline's edge.
            for (k, sign, edge) in [
                (1, -1.0, o[1]),
                (1, 1.0, o[3]),
                (0, -1.0, o[0]),
                (0, 1.0, o[2]),
            ] {
                let lines: Vec<(f64, [f64; 2], [f64; 4])> = plan
                    .dimensions
                    .iter()
                    .filter(|d| d.view == view.id && d.kind == "linear")
                    .filter_map(|d| {
                        let p = d.placed.as_ref()?;
                        let [a, b] = *p.lines.last()?;
                        ((a[k] - b[k]).abs() < 1e-6 && (a[1 - k] - b[1 - k]).abs() > 1.0).then(
                            || {
                                let span = [a[1 - k].min(b[1 - k]), a[1 - k].max(b[1 - k])];
                                (a[k], span, p.label_box)
                            },
                        )
                    })
                    .filter(|(at, _, _)| sign * (at - edge) > 0.5)
                    .collect();
                let mut at: Vec<f64> = lines.iter().map(|l| sign * (l.0 - edge)).collect();
                at.sort_by(f64::total_cmp);
                at.dedup_by(|a, b| (*a - *b).abs() < 0.01);
                if let Some(first) = at.first() {
                    firsts.push(round(*first));
                }
                pitches.extend(at.windows(2).map(|w| round(w[1] - w[0])));
                for (own, _, label) in &lines {
                    let (low, high) = (label[k], label[k + 2]);
                    for (other, span, _) in &lines {
                        if (other - own).abs() < 0.01
                            || span[1] < label[1 - k]
                            || span[0] > label[3 - k]
                        {
                            continue;
                        }
                        clear = clear.min((low - other).max(other - high).max(0.0));
                    }
                }
            }
        }
        (firsts, pitches, clear)
    }

    fn spaced(spacing: Option<&str>, sheet: serde_json::Value) -> Spec {
        let mut sheet = sheet;
        if let Some(spacing) = spacing {
            sheet["dimension_spacing"] = json!(spacing);
        }
        serde_json::from_value(json!({ "sheet": sheet })).unwrap()
    }

    #[test]
    fn compact_lanes_keep_their_pitch_and_label_clearance() {
        let Some(a) = corpus("mfcadpp/1013.step") else {
            return;
        };
        let fixed = json!({"size":"A3","scale":"1:1"});
        for (spacing, first, pitch) in [("normal", 10.0, 7.0), ("compact", 7.0, 5.5)] {
            let p = model::plan_automatic(&a, &spaced(Some(spacing), fixed.clone())).unwrap();
            let (firsts, pitches, clear) = lane_gaps(&a, &p);
            assert_eq!(
                p.sheet.dimension_spacing == model::DimensionSpacing::Compact,
                spacing == "compact"
            );
            assert_eq!(
                firsts.iter().copied().reduce(f64::min),
                Some(first),
                "{spacing}"
            );
            assert!(pitches.contains(&pitch), "{spacing}: {pitches:?}");
            for gap in &pitches {
                let lanes = gap / pitch;
                assert!(
                    (lanes - lanes.round()).abs() < 0.01 && lanes >= 1.0,
                    "{spacing}: {pitches:?}"
                );
            }
            // A label's top stays 1.5 mm clear of the next line.
            assert!(clear >= 1.5, "{spacing}: {clear}");
        }
    }

    #[test]
    fn compact_spacing_is_tried_before_larger_paper() {
        let Some(crowded) = corpus("mfcadpp_holdout/119.step") else {
            return;
        };
        let paper = |p: &Plan| layout::PAGES.iter().position(|q| q.0 == p.sheet.size);
        let compact = |p: &Plan| p.sheet.dimension_spacing == model::DimensionSpacing::Compact;
        // Normal lanes need A3 for this part; compact lanes keep it on A4. (1013 was the witness
        // until its semicircular blind slot was drawn (#233); normal lanes now fit it on A4.)
        let auto = select(&crowded, &Spec::default()).unwrap();
        let normal = select(&crowded, &spaced(Some("normal"), json!({}))).unwrap();
        assert!(compact(&auto) && !compact(&normal));
        assert!(
            paper(&auto) < paper(&normal),
            "{} vs {}",
            auto.sheet.size,
            normal.sheet.size
        );
        assert!(auto.sheet.basis.contains("with compact dimension spacing"));
        assert!(!normal.sheet.basis.contains("compact"));
        // The Spec keeps the author's intent; only the plan records the fallback.
        assert_eq!(auto.spec.sheet.dimension_spacing, None);
    }

    #[test]
    fn a_local_fix_retains_the_compact_fallback() {
        // A part whose finished drawing takes the automatic compact fallback. (mfcadpp/1013 no
        // longer does once its obround pocket callout aims at a straight wall, nor the pocket_z
        // fixture with the 3 mm frame gutter, 2026-10-25, nor mfcadpp_holdout/119 once quiddity
        // recognises its paired-ramp step, 2026-10-26.)
        // Since #661 its through hexagon is dimensioned and it goes to A3, so it is taken without.
        let Some(a) = corpus("mfcadpp_holdout/275.step") else {
            return;
        };
        let real = model::plan_recovered(&a, &Spec::default()).unwrap();
        assert_eq!((&*real.sheet.size, &*real.sheet.scale), ("A3", "1:1"));
        let a = super::without_hexagons(a);
        let mut before = model::plan_recovered(&a, &Spec::default()).unwrap();
        assert_eq!(
            before.sheet.dimension_spacing,
            model::DimensionSpacing::Compact
        );
        // #299 intentionally leaves title-tolerance fixes free of layout pins. This
        // generic retention check supplies a dimension-local remedy instead, keeping
        // all of its original compact-spacing and paper/scale assertions below.
        let dimension = before
            .dimensions
            .iter()
            .find(|d| d.placed.is_some())
            .unwrap();
        before.problems.push(model::Problem {
            code: "tolerance_not_shown".into(),
            fix: vec![crate::items::Op::set(
                format!("dimensions/{}/tolerance", crate::items::key(&dimension.id)),
                json!("±0.1"),
            )],
            ..Default::default()
        });
        crate::fixes::retain_local_layout(&mut before);
        let fix = before
            .problems
            .iter()
            .flat_map(|p| p.offered_fixes())
            .find(|f| f.ops.iter().any(|op| op.path == "sheet/keep_layout"))
            .expect("a retained local fix");
        assert!(
            fix.ops.iter().any(
                |op| op.path == "sheet/dimension_spacing" && op.value == Some(json!("compact"))
            )
        );
        let ops = serde_json::to_value(&fix.ops).unwrap();
        let after = model::plan_recovered(&a, &model::edit(&before.spec, &ops).unwrap()).unwrap();
        assert_eq!(
            after.sheet.dimension_spacing,
            model::DimensionSpacing::Compact
        );
        assert_eq!(
            (&after.sheet.size, &after.sheet.scale),
            (&before.sheet.size, &before.sheet.scale)
        );
    }

    /// When the layout cannot be kept (here the Spec asks for paper the plan did not use), a
    /// local edit and a local move are both offered as whole-sheet ones, without the keep-layout
    /// operations that would claim the sheet stays as it is.
    #[test]
    fn an_unkept_layout_widens_an_edit_and_a_move() {
        let a = fixture();
        let mut plan = model::plan_recovered(&a, &Spec::default()).unwrap();
        let dimension = plan.dimensions.iter().find(|d| d.placed.is_some()).unwrap();
        let (key, view) = (crate::items::key(&dimension.id), dimension.view.clone());
        plan.problems = vec![
            model::Problem {
                code: "tolerance_not_shown".into(),
                fix: vec![crate::items::Op::set(
                    format!("dimensions/{key}/tolerance"),
                    json!("±0.1"),
                )],
                ..Default::default()
            },
            model::Problem {
                code: "annotation_leader_crossing".into(),
                fix: vec![crate::items::Op::set(
                    format!("dimensions/{key}/place"),
                    json!({"side": "left", "view": view}),
                )],
                ..Default::default()
            },
        ];
        let other = if plan.sheet.size == "A2" { "A1" } else { "A2" };
        plan.spec.sheet.size = Some(other.into());
        crate::fixes::retain_local_layout(&mut plan);
        for problem in &plan.problems {
            let fixes = problem.offered_fixes();
            assert_eq!(fixes.len(), 1, "{}", problem.code);
            assert_eq!(fixes[0].scope(), crate::fixes::Scope::Sheet);
            assert!(fixes[0].ops.iter().all(|op| !op.path.starts_with("sheet")));
            assert_eq!(problem.fix, fixes[0].ops);
        }
    }

    #[test]
    fn page_fit_repair_keeps_a_clean_a4_at_full_size() {
        let Some(a) = corpus("mfcadpp/10247.step") else {
            return;
        };
        let plan = select(&a, &Spec::default()).unwrap();
        assert_eq!(
            (plan.sheet.size.as_str(), plan.sheet.scale.as_str()),
            ("A4", "1:1"),
            "{}",
            plan.sheet.basis
        );
        assert!(frame_conflicts(&plan).is_empty());
        assert!(sheet_fit::inside_frames(&a, &plan));
        assert!(model::findings(&plan).clean());
    }

    /// The maintainer's rule of 2026-11-12: a leader that grows with the drawing does not
    /// refuse a larger scale; one that roughly doubles does, beyond a floor for short leaders.
    #[test]
    fn a_leader_refuses_a_larger_scale_when_it_doubles_not_when_it_grows() {
        let a = model::analyse_native(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/rule_pins/grm04_drive_plate.step.gz"),
        )
        .unwrap()
        .1;
        let base = model::plan_recovered(&a, &Spec::default()).unwrap();
        // Every placed callout's leader set to *length* paper mm in all.
        let leaders = |length: f64| {
            let mut plan = base.clone();
            for d in plan.dimensions.iter_mut().filter(|d| d.kind == "callout") {
                let Some(placed) = d.placed.as_mut() else {
                    continue;
                };
                let now: f64 = placed
                    .lines
                    .iter()
                    .map(|s| (s[1][0] - s[0][0]).hypot(s[1][1] - s[0][1]))
                    .sum();
                assert!(now > 0.0, "{}", d.id);
                for [from, to] in &mut placed.lines {
                    for (to, from) in to.iter_mut().zip(*from) {
                        *to = from + (*to - from) * length / now;
                    }
                }
            }
            plan
        };
        assert!(
            base.dimensions
                .iter()
                .any(|d| d.kind == "callout" && d.placed.is_some())
        );
        let longer =
            |now: f64, before: f64| model::longer_callouts(&leaders(now), &leaders(before));
        // 12 mm to 20 mm is eight millimetres more and not double: allowed (refused until now).
        assert!(!longer(20.0, 12.0));
        // 12 mm to 25 mm is more than double and more than the floor longer: refused.
        assert!(longer(25.0, 12.0));
        // 3 mm to 7 mm is more than double but a short leader still: allowed by the floor.
        assert!(!longer(7.0, 3.0));
        assert!(longer(3.0 + model::CALLOUT_GROWTH_FLOOR + 0.5, 3.0));
        assert!(!longer(12.0, 12.0));
        // A reduction keeps the 2 mm rule: no view is drawn larger there to lengthen a leader.
        assert!(model::lengthened_callouts(&leaders(20.0), &leaders(12.0)));
        assert!(!model::lengthened_callouts(&leaders(13.5), &leaders(12.0)));
    }

    #[test]
    fn routing_contacts_do_not_shrink_a_readable_plate() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/revisions/plate_thickened.new.step.gz");
        let a = model::analyse_native(&path).unwrap().1;
        let plan = select(&a, &Spec::default()).unwrap();
        assert_eq!(
            (plan.sheet.size.as_str(), plan.sheet.scale.as_str()),
            ("A4", "1:1"),
            "{}",
            plan.sheet.basis
        );
        let a4 = &plan.sheet_candidates[0];
        assert_eq!(a4.size, "A4");
        assert_eq!(a4.scales, ["1:1"], "{}", plan.sheet.basis);
        assert!(a4.outcome.contains("usable"), "{}", a4.outcome);
        assert_eq!(crate::dims::leader_on_extension(&plan.dimensions).len(), 4);
    }

    #[test]
    fn converging_small_feature_heads_and_additional_crowding_are_not_isolated_contacts() {
        let fixture = |name: &str| {
            model::analyse_native(
                &Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/fixtures")
                    .join(name),
            )
            .unwrap()
            .1
        };
        let a = fixture("rule_pins/grm04_drive_plate.step.gz");
        let small = model::plan_recovered(
            &a,
            &serde_json::from_value(json!({"sheet":{"size":"A4","scale":"2:1"}})).unwrap(),
        )
        .unwrap();
        let large = model::plan_recovered(
            &a,
            &serde_json::from_value(
                json!({"sheet":{"size":"A4","scale":"5:1","dimension_spacing":"compact"}}),
            )
            .unwrap(),
        )
        .unwrap();
        // The 2.4 mm opening prints at 4.8 mm, below the 8 mm threshold.
        // At 5:1 it prints at 12 mm; its annotations can be read independently.
        assert!(crate::dims::converging_terminations(&a, &small));
        assert!(!crate::dims::converging_terminations(&a, &large));
        assert!(isolated_contacts_readable(&a, &small, &large).is_err());
        assert!(
            reduction_readable(&a, &small, &large).is_err(),
            "the convergence backstop applies even without a cosmetic exception"
        );

        let a = fixture("parts/k5/pad-x-positive.step");
        let plan = |scale| {
            model::plan_recovered(
                &a,
                &serde_json::from_value(json!({"sheet":{"size":"A4","scale":scale}})).unwrap(),
            )
            .unwrap()
        };
        let (before, after) = (plan("1:1"), plan("2:1"));
        assert!(crowded_labels(&after) > crowded_labels(&before));
        assert!(isolated_contacts_readable(&a, &after, &before).is_err());
    }

    #[test]
    fn automatic_trials_do_not_claim_an_authored_sheet_request() {
        for file in ["u_channel.step", "u_channel_asymmetric.step"] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/recognition/issues")
                .join(file);
            let a = model::analyse_native(&path).unwrap().1;
            let plan = select(&a, &Spec::default()).unwrap();
            assert_eq!(
                (plan.sheet.size.as_str(), plan.sheet.scale.as_str()),
                ("A4", "1:1"),
                "{file}: {}",
                plan.sheet.basis
            );
            assert!(plan.sheet.default);
            assert!(
                plan.problems
                    .iter()
                    .all(|p| p.severity != "warning" || p.code == "general_tolerance_missing"),
                "{file}: {:?}",
                plan.problems
            );
            assert!(
                !crate::dims::recheck(&a, &plan)
                    .iter()
                    .any(|p| p.code == "leader_through_feature"),
                "{file}: the published leader must clear the hole ink"
            );
            assert!(
                !plan.sheet.basis.contains("as the spec asks"),
                "{}",
                plan.sheet.basis
            );
        }
    }

    /// A clean first estimate kept because every larger scale was turned away is reported as
    /// that ("no alternative ... passed every check"), not as no valid drawing existing. 10046
    /// held this on its own until its isometric cleared the frame gutter and A4 at 2:1 was
    /// taken; with its depth dimension placed four lanes out, the aligned front and side views
    /// need more than A4's width at 2:1, the search turns the scale away, and A4 at 1:1 is kept
    /// clean, as before.
    #[test]
    fn retained_clean_layout_does_not_claim_no_valid_layout_exists() {
        let Some(a) = corpus("mfcadpp/10046.step") else {
            return;
        };
        assert_eq!(
            select(&a, &Spec::default()).unwrap().sheet.scale,
            "2:1",
            "10046 is drawn at 2:1 unless something keeps it at 1:1"
        );
        let spec: Spec = serde_json::from_value(serde_json::json!({
            "dimensions": {"d:envelope/depth.length": {"place": {"side": "right", "lane": 4}}}
        }))
        .unwrap();
        let plan = select(&a, &spec).unwrap();
        assert_eq!(
            (plan.sheet.size.as_str(), plan.sheet.scale.as_str()),
            ("A4", "1:1")
        );
        assert!(model::findings(&plan).clean());
        assert!(
            plan.sheet
                .basis
                .contains("A4 at 2:1: not planned: aligned front and side views need"),
            "{}",
            plan.sheet.basis
        );
        let exhausted: Vec<_> = plan
            .problems
            .iter()
            .filter(|p| p.code == "layout_recovery_exhausted")
            .collect();
        assert_eq!(exhausted.len(), 1, "{:?}", plan.problems);
        for problem in exhausted {
            assert_eq!(problem.severity, "info");
            assert!(problem.message.contains("A4 at 2:1"), "{}", problem.message);
            assert!(
                problem
                    .message
                    .contains("has no hard layout findings or space drops"),
                "{}",
                problem.message
            );
            assert!(
                problem.message.contains("no alternative"),
                "{}",
                problem.message
            );
            assert!(
                !problem.message.contains("has valid and complete"),
                "{}",
                problem.message
            );
            assert!(
                !problem
                    .message
                    .contains("no standard sheet and legible scale yields"),
                "{}",
                problem.message
            );
        }
    }

    #[test]
    fn compact_is_retried_only_for_a_lack_of_lane_room() {
        let a = fixture();
        let plan = model::plan_automatic(&a, &Spec::default()).unwrap();
        assert!(sheet_fit::inside_frames(&a, &plan));
        let with = |code: &str, subjects: &[&str]| {
            let mut p = plan.clone();
            p.problems.push(model::Problem {
                code: code.into(),
                severity: "warning".into(),
                subjects: subjects.iter().map(|s| s.to_string()).collect(),
                ..Default::default()
            });
            compact_may_help(&a, &p)
        };
        assert!(with("page_fit_uncertain", &["sheet"]));
        assert!(with("callout_dropped", &["d:x"]));
        assert!(with("annotation_off_sheet", &["d:x"]));
        // Collisions and unrelated furniture are not cured by tighter lanes.
        assert!(!with("annotation_ink_overlap", &["d:x", "d:y"]));
        assert!(!with("title_field_overflow", &["sheet"]));
        assert!(!with("annotation_off_sheet", &["v:iso"]));
        // Clipped ink far wider than every view's lane saving: no compact retry.
        let mut wide = plan.clone();
        wide.views[0].at[0] += 1000.0;
        wide.views[0].area[0] += 1000.0;
        wide.views[0].area[2] += 1000.0;
        assert!(!sheet_fit::inside_frames(&a, &wide));
        assert!(!compact_may_help(&a, &wide));
    }

    /// A dimension line beside a callout's text is in no report (10047 and 10063 at 2:1 each
    /// ran one against a slot or bore note): a larger scale that adds one is refused.
    #[test]
    fn a_larger_scale_may_not_run_a_dimension_line_beside_a_note() {
        let a = model::analyse_native(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/rule_pins/grm04_drive_plate.step.gz"),
        )
        .unwrap()
        .1;
        let reference = model::plan_automatic(&a, &Spec::default()).unwrap();
        let lined = |d: &&crate::dims::PlannedDimension| {
            d.kind == "linear" && d.placed.as_ref().is_some_and(|p| p.lines.len() > 2)
        };
        // A callout's text with a linear dimension in its view.
        let (note, text) = reference
            .dimensions
            .iter()
            .filter(|c| c.kind == "callout")
            .find_map(|c| {
                let t = c.placed.as_ref()?.label_box;
                (t[2] > t[0]
                    && t[3] > t[1]
                    && reference
                        .dimensions
                        .iter()
                        .filter(lined)
                        .any(|d| d.view == c.view))
                .then(|| (c.clone(), t))
            })
            .expect("a callout beside a linear dimension");
        // That dimension's line run half a millimetre beside the text's edge.
        let judge = |larger: bool| {
            let mut p = reference.clone();
            if larger {
                p.sheet.scale_factor *= 2.0;
            }
            let d = p
                .dimensions
                .iter_mut()
                .find(|d| lined(&&**d) && d.view == note.view)
                .unwrap();
            d.placed.as_mut().unwrap().lines[2] =
                [[text[0], text[1] - 0.5], [text[2], text[1] - 0.5]];
            usable_prepared(&a, &p, &reference, 0.0, None, true, None, None)
        };
        let named = |r: &Result<(), String>| {
            r.as_ref()
                .is_err_and(|why| why.contains("dimension_line_at_note"))
        };
        assert!(named(&judge(true)), "{:?}", judge(true));
        // The displaced drawing's own are inherited, and an unchanged scale is not measured.
        assert!(!named(&judge(false)), "{:?}", judge(false));
    }

    #[test]
    fn plain_parts_keep_normal_spacing_and_explicit_compact_holds() {
        let a = fixture();
        let auto = select(&a, &Spec::default()).unwrap();
        assert_eq!(
            auto.sheet.dimension_spacing,
            model::DimensionSpacing::Normal
        );
        let (firsts, _, _) = lane_gaps(&a, &auto);
        assert!(
            !firsts.is_empty() && firsts.iter().all(|f| *f >= 10.0),
            "{firsts:?}"
        );
        let compact = select(&a, &spaced(Some("compact"), json!({}))).unwrap();
        assert_eq!(
            compact.sheet.dimension_spacing,
            model::DimensionSpacing::Compact
        );
        let (firsts, _, _) = lane_gaps(&a, &compact);
        assert_eq!(firsts.iter().copied().reduce(f64::min), Some(7.0));
        assert!(
            serde_json::from_value::<Spec>(json!({"sheet":{"dimension_spacing":"tight"}})).is_err()
        );
    }

    #[test]
    fn extension_clearance_uses_padding_and_baseline_item_pairs() {
        let a = fixture();
        let mut p = model::plan_automatic(&a, &Spec::default()).unwrap();
        let mut linear = p.dimensions[0].clone();
        linear.id = "linear".into();
        linear.kind = "linear".into();
        let ink = linear.placed.as_mut().unwrap();
        ink.lines = vec![
            [[20., 20.], [20., 40.]],
            [[20., 20.], [20., 40.]],
            [[20., 40.], [30., 40.]],
        ];
        ink.arrows = vec![[[20., 40.], [22., 40.]], [[30., 40.], [28., 40.]]];
        let mut callout = linear.clone();
        callout.id = "callout".into();
        callout.kind = "callout".into();
        let ink = callout.placed.as_mut().unwrap();
        ink.lines = vec![[[21., 30.], [25., 30.]]];
        ink.arrows.truncate(1);
        ink.label_box = [22., 10., 25., 12.];
        p.dimensions = vec![linear, callout];
        let contacts = |p: &Plan| {
            failures(&a, p, 0.)
                .into_iter()
                .filter(|(code, _)| code == "leader_on_extension")
                .collect::<BTreeSet<_>>()
        };
        let inherited = contacts(&p);
        assert_eq!(
            inherited.len(),
            1,
            "inclusive 1 mm corridor; one pair per owner"
        );
        assert!(contacts(&p).difference(&inherited).next().is_none());
        p.dimensions[1].id = "another-callout".into();
        assert_eq!(contacts(&p).difference(&inherited).count(), 1);
        p.dimensions[1].placed.as_mut().unwrap().lines[0][0][0] = 21.001;
        assert!(contacts(&p).is_empty());
        p.dimensions[1].placed.as_mut().unwrap().label_box = [21., 25., 24., 27.];
        assert_eq!(contacts(&p).len(), 1, "padded text also counts");
        p.dimensions[1].placed = None;
        assert!(contacts(&p).is_empty());
    }

    #[test]
    fn smaller_sheets_do_not_gain_extension_contacts() {
        for file in [
            "gramel/GRM-03_thumbwheel_drive_screw.step",
            "ttt_inputs/sm-hanger.step",
        ] {
            let Some(a) = corpus(file) else { continue };
            let p = model::plan_recovered(&a, &Spec::default()).unwrap();
            assert!(
                crate::dims::leader_on_extension(&p.dimensions).is_empty(),
                "{file}"
            );
            // #221: GRM-03's A4 trial is finished free of its contact, so A4 is kept. #163: the
            // hanger's A4 trial, judged by its ink rather than an empty band past the border,
            // is free of contacts too (asserted above for every sheet), so A4 is kept.
            assert_eq!(p.sheet.size, "A4", "{file}");
        }
    }

    #[test]
    fn retaining_bare_pin_ink_does_not_ignore_other_author_decisions() {
        let a = fixture();
        let canonical = model::plan_automatic(&a, &Spec::default()).unwrap();
        let dimension = canonical
            .dimensions
            .iter()
            .find(|d| d.placed.is_some() && d.kind == "linear")
            .unwrap();
        let id = &dimension.id;
        let mut spec: Spec = serde_json::from_value(json!({
            "dimensions":{id:{"place":{"pinned":true}}}
        }))
        .unwrap();
        let base = model::pin_base(&spec);
        assert!(only_bare_pins(&spec, &base, &canonical));
        spec.dimensions
            .get_mut(id)
            .unwrap()
            .place
            .as_mut()
            .unwrap()
            .offset = Some([0., 0.]);
        assert!(only_bare_pins(&spec, &base, &canonical));
        spec.dimensions
            .get_mut(id)
            .unwrap()
            .place
            .as_mut()
            .unwrap()
            .offset = Some([1., 0.]);
        assert!(!only_bare_pins(&spec, &base, &canonical));
        spec.dimensions
            .get_mut(id)
            .unwrap()
            .place
            .as_mut()
            .unwrap()
            .offset = None;
        spec.dimensions
            .get_mut(id)
            .unwrap()
            .place
            .as_mut()
            .unwrap()
            .view = Some("not-a-view".into());
        assert!(!only_bare_pins(&spec, &base, &canonical));
        assert!(model::plan_recovered(&a, &spec).is_err());
        spec.dimensions
            .get_mut(id)
            .unwrap()
            .place
            .as_mut()
            .unwrap()
            .view = Some(dimension.view.trim_start_matches("v:").into());
        assert!(only_bare_pins(&spec, &base, &canonical));
        spec.dimensions.get_mut(id).unwrap().omit = true;
        assert!(!only_bare_pins(&spec, &base, &canonical));
        spec.dimensions.get_mut(id).unwrap().omit = false;
        spec.views.entry("iso".into()).or_default().omit = true;
        assert!(!only_bare_pins(&spec, &base, &canonical));
    }

    #[test]
    fn automatic_pins_keep_canonical_paper_scale_and_sheet_count() {
        let Some(a) = corpus("gramel/GRM-03_thumbwheel_drive_screw.step") else {
            return;
        };
        let tapped = model::analyse_native(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/pmi/step/string_post_tapped.step.gz"),
        )
        .unwrap()
        .1;
        let ftc08 = corpus("nist/nist_ftc_08_asme1_rc.stp");
        for a in [&tapped, &a].into_iter().chain(ftc08.as_ref()) {
            let canonical = model::plan_recovered(a, &Spec::default()).unwrap();
            let id = &canonical
                .dimensions
                .iter()
                .find(|d| d.kind == "callout" && d.placed.is_some())
                .unwrap()
                .id;
            let s: Spec = serde_json::from_value(json!({
                "dimensions": {id: {"place": {"pinned": true}}}
            }))
            .unwrap();
            let pinned = model::plan_recovered(a, &s).unwrap();
            let choice = |p: &Plan| (p.sheet.size.clone(), p.sheet.scale.clone(), p.sheets.len());
            assert_eq!(choice(&pinned), choice(&canonical));
            assert!(pinned.spec.sheet.size.is_none());
            assert!(pinned.spec.sheet.scale.is_none());
            assert!(pinned.spec.sheets.as_ref().and_then(|s| s.max).is_none());
            for d in &canonical.dimensions {
                let replayed = pinned.dimensions.iter().find(|p| p.id == d.id).unwrap();
                assert_eq!(replayed.placed, d.placed, "bare pin moved {}", d.id);
            }
        }
    }

    /// Opt-in survey of the *unrestricted* explicit-paper planner. Normal tests
    /// exercise the bound below; this audit is deliberately separate from timing.
    #[test]
    #[ignore = "set DRAFTWRIGHT_SHEET_BOUND_SURVEY to a JSON array of analysis/baseline/selected paths"]
    fn corpus_bound_survey() {
        let path = std::env::var("DRAFTWRIGHT_SHEET_BOUND_SURVEY").unwrap();
        let rows: Vec<serde_json::Value> =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let mut results = Vec::new();
        let mut counterexamples = Vec::new();
        for row in rows {
            let read = |key: &str| std::fs::read(row[key].as_str().unwrap()).unwrap();
            let analysis: Analysis = serde_json::from_slice(&read("analysis")).unwrap();
            let baseline: Plan = serde_json::from_slice(&read("baseline")).unwrap();
            let selected: Plan = serde_json::from_slice(&read("selected")).unwrap();
            if !selected
                .sheet_candidates
                .iter()
                .any(|r| r.kind.as_deref() == Some(RULED_OUT))
            {
                continue;
            }
            // Match production's baseline preparation scope, including its
            // existing canonical and established-route policies.
            crate::planning::with(&analysis, || {
                let baseline = model::plan_automatic(&analysis, &baseline.spec).unwrap();
                let floor = readable_floor(&analysis, &baseline, &baseline.spec);
                let bound_floor = floor;
                std::fs::write(
                    format!("{path}.{}.baseline.json", row["name"].as_str().unwrap()),
                    serde_json::to_vec(&baseline).unwrap(),
                )
                .unwrap();
                let estimate = Estimate::new(&analysis, &baseline);
                let mut inherited = failures(&analysis, &baseline, floor);
                inherited.extend(baseline.problems.iter().map(problem_key));
                for request in &selected.sheet_candidates {
                    if request.kind.as_deref() != Some(RULED_OUT) {
                        continue;
                    }
                    assert!(
                        estimate
                            .scale(&request.size, request.max, bound_floor)
                            .is_none()
                    );
                    let mut forced = baseline.spec.clone();
                    forced.sheet.size = Some(request.size.clone());
                    forced.sheet.scale = None;
                    if request.max > 1 {
                        forced.sheets.get_or_insert_with(Default::default).max =
                            Some(request.max as u32);
                    }
                    let full_path = format!(
                        "{path}.{}-{}-{}.full.json",
                        row["name"].as_str().unwrap(),
                        request.size,
                        request.max
                    );
                    let full = if let Ok(bytes) = std::fs::read(&full_path) {
                        Ok(serde_json::from_slice::<Plan>(&bytes).unwrap())
                    } else {
                        let result = model::plan_automatic(&analysis, &forced);
                        if let Ok(plan) = &result {
                            std::fs::write(&full_path, serde_json::to_vec(plan).unwrap()).unwrap();
                        }
                        result
                    };
                    let codes: BTreeSet<_> = match &full {
                        Ok(plan) => failures(&analysis, plan, floor)
                            .difference(&inherited)
                            .map(|(c, _)| c.clone())
                            .collect(),
                        Err(error) => BTreeSet::from([error.message.clone()]),
                    };
                    if codes.is_empty() {
                        counterexamples.push(format!(
                            "{} {} max={}",
                            row["name"], request.size, request.max
                        ));
                    }
                    let result = json!({"name":row["name"], "size":request.size, "max":request.max, "codes":codes,
                        "full_choice":full.as_ref().ok().map(|p| (&p.sheet.size, &p.sheet.scale, 1+p.sheets.len()))});
                    eprintln!("{}", result);
                    results.push(result);
                }
            });
        }
        std::fs::write(
            format!("{path}.results.json"),
            serde_json::to_vec_pretty(&results).unwrap(),
        )
        .unwrap();
        assert!(
            counterexamples.is_empty(),
            "false refusals: {counterexamples:?}"
        );
    }

    #[test]
    fn paper_bands_and_furniture_do_not_shrink_with_the_outline() {
        let estimate = Estimate {
            units: Default::default(),
            views: vec![("v:front".into(), [100.0, 80.0], [280.0, 15.0])],
            blocks: Vec::new(),
            first_blocks: 0,
            scale: 1.0,
            aligned: true,
        };
        // An outline-only test would accept A4 at 1:10. A fixed-width
        // annotation reservation exceeds it even with additional sheets.
        assert_eq!(estimate.scale("A4", 1, 0.1), None);
        assert_eq!(estimate.scale("A4", 2, 0.1), None);
        assert_eq!(estimate.scale("A3", 1, 0.1), Some(1.0));
        let with_table = Estimate {
            units: Default::default(),
            blocks: vec![vec![[401.0, 20.0]]],
            ..estimate
        };
        assert_eq!(with_table.scale("A3", 9, 0.1), None);
    }

    #[test]
    fn a_tall_hole_table_is_judged_in_its_split_form() {
        // CTC-02's plan schedule: 115 × 441 mm whole, too tall for A2's 394 mm; split into
        // two blocks it is 236 × 231 mm and does not rule A2 out.
        let whole = [115.0, 441.0];
        let split = [236.0, 231.0];
        let estimate = |blocks| Estimate {
            units: Default::default(),
            views: vec![("v:front".into(), [200.0, 100.0], [0.0; 2])],
            blocks,
            first_blocks: 1,
            scale: 1.0,
            aligned: true,
        };
        assert!(!estimate(vec![vec![whole]]).fits("A2", 1, 1.0));
        assert!(estimate(vec![vec![whole, split]]).fits("A2", 1, 1.0));
        // A table that fits whole is judged whole, as it is laid out.
        assert!(estimate(vec![vec![whole, split]]).fits("A1", 1, 1.0));
        assert!(
            estimate(vec![vec![whole]])
                .shortfall("A2", 1, 1.0)
                .is_some_and(|s| s.starts_with("a table needs 115 × 441 mm"))
        );
    }

    #[test]
    fn tall_furniture_must_fit_beside_both_aligned_principals() {
        let estimate = Estimate {
            units: Default::default(),
            views: vec![
                ("v:front".into(), [200.0, 100.0], [0.0; 2]),
                ("v:side".into(), [70.0, 100.0], [0.0; 2]),
            ],
            blocks: vec![vec![[150.0, 238.0]]],
            first_blocks: 1,
            scale: 1.0,
            aligned: true,
        };
        // Total area and every individual side fit A3. The tall schedule
        // forces both aligned projections beside it; their widths do not.
        assert!(!estimate.fits("A3", 1, 1.0));
        assert!(!estimate.fits("A3", 2, 1.0));
        assert!(estimate.fits("A3", 1, 0.5));
        let movable = Estimate {
            units: Default::default(),
            first_blocks: 0,
            ..estimate
        };
        assert!(!movable.fits("A3", 1, 1.0));
        assert!(movable.fits("A3", 2, 1.0));
    }

    #[test]
    fn stacked_front_and_plan_rule_out_only_a_single_sheet() {
        // Each view fits A2 alone, but stacked they exceed its 400 mm drawable height.
        // With a second sheet R5 may give the plan its own page, so the estimate
        // must not rule that request out.
        let estimate = Estimate {
            units: Default::default(),
            views: vec![
                ("v:front".into(), [400.0, 100.0], [0.0; 2]),
                ("v:plan".into(), [400.0, 320.0], [0.0; 2]),
            ],
            blocks: Vec::new(),
            first_blocks: 0,
            scale: 1.0,
            aligned: true,
        };
        assert!(
            estimate
                .shortfall("A2", 1, 1.0)
                .is_some_and(|s| s.starts_with("aligned front and plan views need at least"))
        );
        assert_eq!(estimate.shortfall("A2", 2, 1.0), None);
        // NIST CTC-04 is the corpus case: a full plan on two A2 sheets precedes one A1.
        let Some(a) = corpus("nist/nist_ctc_04_asme1_rd.stp") else {
            return;
        };
        let p = model::plan_recovered(&a, &Spec::default()).unwrap();
        assert_eq!(
            (
                p.sheet.size.as_str(),
                p.sheet.scale.as_str(),
                1 + p.sheets.len()
            ),
            ("A2", "1:5", 2)
        );
        let two = p
            .sheet_candidates
            .iter()
            .find(|c| c.size == "A2" && c.max == 2)
            .unwrap();
        assert_eq!(two.kind, None);
        // Section A-A moves to sheet 2, but its cutting line stays drawn on the plan:
        // no hole-schedule tag there may sit on it.
        assert!(p.views.iter().any(|v| v.cut.is_some() && v.sheet == 2));
        let plan = p.views.iter().find(|v| v.id == "v:plan").unwrap();
        let cut = plan
            .line_work
            .iter()
            .find(|w| w.kind == "cutting_plane")
            .unwrap();
        let crate::output::Curve::Line(a, b) = cut.curves[0] else {
            panic!("cutting-plane line work is a line");
        };
        let tags: Vec<_> = p
            .balloons
            .iter()
            .filter(|t| t.view == "v:plan")
            .filter_map(|t| t.label_box.map(|r| (&t.id, r)))
            .collect();
        assert!(!tags.is_empty());
        for (id, r) in tags {
            let across = r[0] < a[0].max(b[0]) && r[2] > a[0].min(b[0]);
            assert!(
                !(across && r[1] < a[1] && r[3] > a[1]),
                "{id} sits on the cutting line"
            );
        }
    }

    #[test]
    fn a_ruled_out_request_states_its_shortfall_and_paper() {
        let estimate = Estimate {
            units: Default::default(),
            views: vec![("v:front".into(), [100.0, 80.0], [280.0, 15.0])],
            blocks: Vec::new(),
            first_blocks: 0,
            scale: 1.0,
            aligned: true,
        };
        // Even at the smallest readable scale the fixed band exceeds A4's 271 mm (277 mm inside
        // the frame, less the 3 mm frame gutter on each side).
        assert_eq!(estimate.scale("A4", 1, 0.5), None);
        assert_eq!(
            estimate.ruled_out("A4", 1, 0.5),
            "ruled out: the front view with its annotation bands needs at least 330 × 55 mm at 1:2; \
             A4 drawable area is 271 × 184 mm; 1:2 is the smallest readable scale"
        );
        // These trials also appear in public recovery messages, including
        // when a principal view was omitted. Name views as the drawing does.
        for (id, name) in [
            ("v:front", "the front view"),
            ("v:plan", "the plan view"),
            ("v:side", "the side view"),
            ("v:section_aa", "section A–A"),
        ] {
            let mut named = estimate.clone();
            named.views[0].0 = id.into();
            let message = named.ruled_out("A4", 1, 0.5);
            assert!(message.starts_with(&format!("ruled out: {name} with its annotation bands")));
            assert_eq!(crate::wording::carries_id(&message), None, "{message}");
        }
        // A floor above every standard scale has no smallest readable scale to cite.
        assert!(
            estimate
                .ruled_out("A3", 1, 20.0)
                .starts_with("ruled out: no standard scale reaches the readable floor")
        );
    }

    #[test]
    fn an_estimate_at_the_limit_is_not_ruled_out() {
        // The necessary test refuses only a strict excess: a footprint exactly filling the
        // drawable width is planned in full.
        let at_limit = |width: f64| Estimate {
            units: Default::default(),
            views: vec![("v:front".into(), [width - 20.0, 100.0], [20.0, 10.0])],
            blocks: Vec::new(),
            first_blocks: 0,
            scale: 1.0,
            aligned: true,
        };
        // A4's drawable width inside the 3 mm frame gutter.
        assert_eq!(at_limit(271.0).scale("A4", 1, 1.0), Some(1.0));
        assert_eq!(at_limit(271.01).scale("A4", 1, 1.0), None);
        // mfcadpp holdout 317's aligned front and side estimate is within 5% of A4's drawable
        // width at 1:2, and that full trial is the winner. (mfcadpp 10163 was this case until
        // quiddity-rust 0.2.0 read one fewer fillet and it moved off the limit.) Its plan view,
        // which no dimension needs, is named so that it is kept (#222 would leave it out and
        // reach 1:1 off the limit).
        let Some(a) = corpus("mfcadpp_holdout/317.step") else {
            return;
        };
        let spec: Spec = serde_json::from_value(json!({"views": {"plan": {}}})).unwrap();
        let p = model::plan_recovered(&a, &spec).unwrap();
        assert_eq!(
            (
                p.sheet.size.as_str(),
                p.sheet.scale.as_str(),
                p.sheets.len()
            ),
            ("A4", "1:2", 0)
        );
        assert_eq!(p.sheet_candidates.len(), 1);
        let trial = p.sheet_candidates.last().unwrap();
        assert_eq!((trial.size.as_str(), trial.max), ("A4", 1));
        assert_eq!(trial.kind, None);
        assert_eq!(trial.scales, ["1:1", "1:2"]);
        assert_eq!(trial.scales.last(), Some(&p.sheet.scale));
        assert_eq!(
            trial.outcome,
            "A4: usable at 1:2 (1 sheet(s)); nothing clipped, readable scale, no unreadable ink or required losses"
        );
        crate::planning::with(&a, || {
            let baseline = model::plan_automatic(&a, &spec).unwrap();
            let estimate = Estimate::new(&a, &baseline);
            assert!(estimate.fits("A4", 1, 0.5));
            let wider = Estimate {
                units: Default::default(),
                views: estimate
                    .views
                    .iter()
                    .map(|(id, o, b)| (id.clone(), [o[0] * 1.05, o[1]], [b[0] * 1.05, b[1]]))
                    .collect(),
                ..estimate
            };
            assert!(!wider.fits("A4", 1, 0.5));
        });
    }

    #[test]
    fn primary_step_readability_bounds_both_a4_requests() {
        let Some(a) = corpus("cadgenbench/threaded_connector_109.step") else {
            return;
        };
        let p = model::plan_recovered(&a, &Spec::default()).unwrap();
        assert_eq!(
            (p.sheet.size.as_str(), p.sheet.scale.as_str()),
            ("A3", "1:5")
        );
        assert_eq!(p.sheet_candidates.len(), 2);
        for candidate in &p.sheet_candidates[..1] {
            assert_eq!(candidate.size, "A4");
            assert!(candidate.scales.is_empty());
            assert_eq!(candidate.kind.as_deref(), Some(RULED_OUT));
            assert!(candidate.outcome.starts_with("ruled out: "));
        }
    }

    #[test]
    fn all_preferred_scales_are_considered_before_spending_more_paper_for_route_quality() {
        // 2026-11-14: the smaller below-band reference makes GRM-02's first
        // clean A4 2:1 trial usable; no larger paper or smaller scale is needed.
        let a = model::analyse_native(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/parts/grm02.step"),
        )
        .unwrap()
        .1;
        let p = model::plan_recovered(&a, &Spec::default()).unwrap();
        let a4 = &p.sheet_candidates[0];
        assert_eq!((a4.size.as_str(), a4.max), ("A4", 1));
        assert_eq!(a4.scales, ["2:1"], "{}", p.sheet.basis);
        // The changed reference's measured bands still rule out 5:1 before planning.
        assert!(p.sheet.basis.contains("A4 at 5:1: not planned: aligned front and side views need at least 286 mm across at 5:1; A4 drawable area is 271 × 184 mm"),"{}",p.sheet.basis);
        assert!(a4.outcome.contains("usable at 2:1"), "{}", a4.outcome);
        assert_eq!(p.sheet_candidates.len(), 1);
        assert!(model::findings(&p).clean());
        assert_eq!(
            (p.sheet.size.as_str(), p.sheet.scale.as_str()),
            ("A4", "2:1")
        );
        // Keep a refused-small-paper case: both feasible preferred A4 scales
        // must actually be tried, in order, before clean A3 is allowed.
        let a = model::analyse_native(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/pmi/step/assembly_plate_pin.step.gz"),
        )
        .unwrap()
        .1;
        let p = model::plan_recovered(&a, &Spec::default()).unwrap();
        assert_eq!(p.sheet_candidates[0].size, "A4");
        assert_eq!(
            p.sheet_candidates[0].scales,
            ["1:1", "1:2"],
            "{}",
            p.sheet.basis
        );
        assert!(!p.sheet_candidates[0].outcome.contains("usable"));
        assert_eq!(p.sheet_candidates[1].size, "A3");
        for scale in ["1:1", "1:2"] {
            let trial = p
                .sheet
                .basis
                .rfind(&format!("A4 at {scale} (Normal)"))
                .unwrap();
            let larger = p.sheet.basis.rfind("A3 at 1:1 (Normal)").unwrap();
            assert!(trial < larger, "{}", p.sheet.basis);
        }
        // The gear blank's A4 trial is usable at its first scale (#163).
        let a = model::analyse_native(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/parts/gear_blank.step"),
        )
        .unwrap()
        .1;
        let p = model::plan_recovered(&a, &Spec::default()).unwrap();
        let a4 = &p.sheet_candidates[0];
        assert_eq!((a4.size.as_str(), a4.max), ("A4", 1));
        assert!(a4.outcome.contains("usable"), "{}", a4.outcome);
        assert_eq!(a4.scales.len(), 1, "{}", p.sheet.basis);
        // GRM-03's A4 trial gained only a contact its finishing pass clears (#221): usable at
        // its first scale.
        let Some(a) = corpus("gramel/GRM-03_thumbwheel_drive_screw.step") else {
            return;
        };
        let p = model::plan_recovered(&a, &Spec::default()).unwrap();
        let a4 = &p.sheet_candidates[0];
        assert_eq!((a4.size.as_str(), a4.max), ("A4", 1));
        assert!(a4.outcome.contains("usable"), "{}", a4.outcome);
        assert_eq!(a4.scales.len(), 1, "{}", p.sheet.basis);
        // 10255's A4 trial runs off the sheet: lack of room earns one smaller scale.
        let Some(a) = corpus("mfcadpp/10255.step") else {
            return;
        };
        let p = model::plan_recovered(&a, &Spec::default()).unwrap();
        assert_eq!(
            (p.sheet.size.as_str(), p.sheet.scale.as_str()),
            ("A3", "2:1")
        );
        assert!(p.sheet_candidates.iter().all(preferred_scales_descend));
    }

    #[test]
    fn tapped_posts_keep_readable_scale_and_prefer_complete_allocation() {
        for (file, maximum, size, scale, extra_sheets) in [
            ("string_post_tapped", "A4", "A4", "5:1", 1),
            ("string_post_tapped", "A3", "A3", "5:1", 0),
        ] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("tests/fixtures/pmi/step/{file}.step.gz"));
            let a = model::analyse_native(&path).unwrap().1;
            let s: Spec =
                serde_json::from_value(json!({"sheet":{"preferred_max_size":maximum}})).unwrap();
            let p = model::plan_recovered(&a, &s).unwrap();
            assert_eq!(
                (
                    p.sheet.size.as_str(),
                    p.sheet.scale.as_str(),
                    p.sheets.len()
                ),
                (size, scale, extra_sheets),
                "{file}: {}",
                p.sheet.basis
            );
            assert!(model::findings(&p).clean(), "{}", p.sheet.basis);
            assert!(p.sheet_candidates.iter().all(preferred_scales_descend));
        }
    }

    #[test]
    fn descending_trials_keep_clean_reductions_and_reject_new_ink() {
        for (file, hexagons, size, scale) in [
            // #222: its plan view, which no dimension needs, is left out, and 2:1 fits.
            ("mfcadpp/10020.step", false, "A4", "2:1"),
            // Its two hexagons' centres and the through one's callout (#661) need the plan view.
            ("mfcadpp/10020.step", true, "A4", "1:1"),
            // 2026-11-14: below-band paper preference and measured packing
            // keep this paired-ramp step clean on A4 at 1:1.
            ("mfcadpp/10033.step", true, "A4", "1:1"),
            ("mfcadpp/10163.step", false, "A4", "1:1"),
            ("mfcadpp/10163.step", true, "A3", "1:1"),
            // Usable on preferred A3, as on main: nothing clipped and nothing lost.
            ("cadgenbench_inputs/cgb245.step", true, "A3", "1:5"),
            // The close-ordinate estimate is not an actual drop: the final
            // schedule and dimensions carry all required locations on A3.
            ("nist/nist_ftc_07_asme1_rd.stp", true, "A3", "1:5"),
        ] {
            let Some(mut a) = corpus(file) else {
                return;
            };
            if !hexagons {
                a = super::without_hexagons(a);
            }
            // Retain the reviewed ISO/metric reductions, including FTC-07 RD.
            let spec = Spec {
                units: crate::units::Units::Mm,
                ..Spec::default()
            };
            let p = model::plan_recovered(&a, &spec).unwrap();
            assert_eq!(
                (
                    p.sheet.size.as_str(),
                    p.sheet.scale.as_str(),
                    p.sheets.len()
                ),
                (size, scale, 0),
                "{file}: {}",
                p.sheet.basis
            );
            assert!(p.sheet_candidates.iter().all(preferred_scales_descend));
        }
    }

    #[test]
    fn absurd_sheets_max_is_refused_and_never_sizes_the_requests() {
        let spec: Spec =
            serde_json::from_value(json!({"sheets":{"max":4_000_000_000u32}})).unwrap();
        assert!(crate::sheets::check_max(&spec).is_err());
        assert!(requests(&spec).len() <= 9 * spec.pages().len());
    }

    #[test]
    fn fixed_pair_scope_does_not_leak_into_explicit_requests() {
        assert!(!crate::planning::is_fixed_pair());
        crate::planning::fixed_pair(|| {
            assert!(crate::planning::is_fixed_pair());
            crate::nominal::with_comparison(|| assert!(!crate::planning::is_fixed_pair()));
            assert!(crate::planning::is_fixed_pair());
            crate::planning::explicit_pair(|| {
                assert!(!crate::planning::is_fixed_pair());
                assert!(crate::planning::bounded_pair());
            });
            assert!(crate::planning::is_fixed_pair());
            let explicit_panicked = std::panic::catch_unwind(|| {
                crate::planning::explicit_pair(|| panic!("explicit trial refused"))
            });
            assert!(explicit_panicked.is_err());
            assert!(crate::planning::is_fixed_pair());
            let panicked = std::panic::catch_unwind(|| {
                crate::planning::fixed_pair(|| panic!("trial refused"))
            });
            assert!(panicked.is_err());
            assert!(crate::planning::is_fixed_pair());
        });
        assert!(!crate::planning::is_fixed_pair());
        assert!(!crate::planning::bounded_pair());
    }

    #[test]
    fn fits_a4_reuses_the_only_baseline() {
        let a = fixture();
        let p = model::plan_recovered(&a, &Spec::default()).unwrap();
        assert_eq!(p.sheet.size, "A4");
        assert_eq!(p.sheet_candidates.len(), 1);
        assert!(p.sheet_candidates[0].outcome.contains("usable at"));
    }

    fn inspection_spec(printer: &str) -> Spec {
        let mut rows = vec![json!(["INSPECTION SCHEDULE", "CHECKED"])];
        rows.extend((0..12).map(|i| json!([format!("FORM AND SIZE {}", "X".repeat(60)), i])));
        serde_json::from_value(json!({"sheet":{"preferred_max_size":printer}, "sheets":{"smallest_scale":"5:1"}, "hole_table":"never", "tables":[{"id":"t:1","rows":rows,"prefer":"tr"}]})).unwrap()
    }

    #[test]
    fn a4_printer_uses_two_a4_sheets() {
        let Some(a) = corpus("gramel/string_post.step") else {
            return;
        };
        let s = inspection_spec("A4");
        let p = model::plan_recovered(&a, &s).unwrap();
        assert_eq!(
            (p.sheet.size.as_str(), p.sheets.len()),
            ("A4", 1),
            "{}",
            p.sheet.basis
        );
        assert_eq!(p.sheet.scale, "5:1");
        assert_eq!(p.sheet_candidates.len(), 2);
        assert_eq!(p.spec.sheets.as_ref().unwrap().max, None);
        let mut forced = s.clone();
        forced.sheet.size = Some("A4".into());
        forced.sheets.as_mut().unwrap().max = Some(2);
        let q = model::plan_automatic(&a, &forced).unwrap();
        assert!(model::carries_required(&q, &p));
        assert!(sheet_fit::inside_frames(&a, &p));
        assert!(model::findings(&p).clean());
    }

    #[test]
    fn a3_printer_uses_one_a3_for_the_same_drawing() {
        let Some(a) = corpus("gramel/string_post.step") else {
            return;
        };
        let p = model::plan_recovered(&a, &inspection_spec("A3")).unwrap();
        assert_eq!(
            (p.sheet.size.as_str(), p.sheets.len()),
            ("A3", 0),
            "{}",
            p.sheet.basis
        );
        assert_eq!(p.sheet.scale, "5:1");
        assert_eq!(p.sheet_candidates.len(), 2);
    }

    #[test]
    fn needs_a3_and_stops_before_replaying_the_baseline() {
        let Some(a) = corpus("cadgenbench/threaded_connector_109.step") else {
            return;
        };
        let s: Spec = serde_json::from_value(json!({"sheet":{"preferred_max_size":"A3"}})).unwrap();
        let p = model::plan_recovered(&a, &s).unwrap();
        assert_eq!(p.sheet.size, "A3", "{}", p.sheet.basis);
        assert_eq!(p.sheet_candidates.len(), 2);
        assert!(p.sheet_candidates[1].outcome.contains("usable at"));
    }

    #[test]
    fn default_preferences_never_keep_a_clipped_large_part() {
        let (part, a) = model::analyse_native(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/pmi/step/nist_stc_09_asme1_ap242-e4.stp.gz"),
        )
        .unwrap();
        // This regression pins the reviewed A1 metric frame and 67.07 mm witnesses.
        let spec = Spec {
            units: crate::units::Units::Mm,
            ..Spec::default()
        };
        let p = model::plan_recovered(&a, &spec).unwrap();
        assert!(sheet_fit::inside_frames(&a, &p), "{}", p.sheet.basis);
        let font = crate::text::Font::new(crate::api::MONO.to_vec()).unwrap();
        let drawing = model::render(&part, &a, &p, &font).unwrap();
        let structural = crate::lint::structural::check(&drawing);
        assert!(!structural.iter().any(|q| matches!(
            q.code.as_str(),
            "annotation_off_sheet" | "pinned_view_off_sheet"
        )));
        // accepted regression, pzfreo/draftwright#452 (Paul 2026-11-13); restore when fixed
        assert_eq!(
            (p.sheet.size.as_str(), p.sheet.scale.as_str()),
            ("A1", "1:2")
        );
        assert_eq!(p.sheet.scale_factor, 0.5);
        assert!(!p.problems.iter().any(|q| matches!(
            q.code.as_str(),
            "annotation_off_sheet" | "pinned_view_off_sheet"
        )));
        // The value-less `2X R` and `4X R` common labels are refused (#214).
        assert_eq!(p.gdt.len(), 26);
        let slot = p
            .dimensions
            .iter()
            .find(|d| d.id == "d:f:slot:f102/slot_length.length")
            .unwrap()
            .placed
            .as_ref()
            .unwrap();
        // accepted regression, pzfreo/draftwright#452 (Paul 2026-11-13); restore when fixed
        assert_eq!(
            slot.lines[..2]
                .iter()
                .map(|[a, b]| ((a[1] - b[1]).abs() * 1_000_000.).round() as i64)
                .collect::<Vec<_>>(),
            [67_070_000, 67_070_000]
        );
        let exceeded = !["A4", "A3"].contains(&p.sheet.size.as_str()) || p.sheets.len() > 1;
        let notices: Vec<_> = p
            .problems
            .iter()
            .filter(|p| p.code == "sheet_preference_exceeded")
            .collect();
        assert_eq!(notices.len(), usize::from(exceeded));
        if let Some(n) = notices.first() {
            assert_eq!(n.severity, "info");
        }
        assert!(
            p.sheet_candidates
                .iter()
                .all(|c| c.preferred_max_size == "A3" && c.preferred_max_sheets == 2)
        );
        for d in &p.dimensions {
            if let crate::items::State::NotDrawable { reason_code } = &d.state {
                assert!(
                    p.problems
                        .iter()
                        .any(|q| q.code == *reason_code && q.subjects.contains(&d.id)),
                    "unreported {}",
                    d.id
                );
            }
        }
    }

    #[test]
    fn one_advisory_identifies_both_exceeded_preferences() {
        let a = fixture();
        let spec = Spec::default();
        let mut p = model::plan_automatic(&a, &spec).unwrap();
        p.sheet.size = "A2".into();
        p.sheets = vec![p.sheet.clone(), p.sheet.clone()];
        let p = finish_choice(p, &spec, Vec::new(), "test");
        let notices: Vec<_> = p
            .problems
            .iter()
            .filter(|p| p.code == "sheet_preference_exceeded")
            .collect();
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].severity, "info");
        assert_eq!(notices[0].labels().impact, crate::finding::Impact::Advisory);
        assert!(notices[0].message.contains("paper size and sheet count"));
        assert!(notices[0].message.contains("3 sheet(s) of A2"));
        assert!(notices[0].fix.is_empty());
    }

    #[test]
    fn principal_blocks_keep_their_annotations_and_scale_on_separate_sheets() {
        let a = fixture();
        let spec: Spec = serde_json::from_value(
            json!({"sheet":{"size":"A1","scale":"5:1"},"views":{"iso":{"omit":true}}}),
        )
        .unwrap();
        let source = model::plan_automatic(&a, &spec).unwrap();
        let split = crate::sheets::separate_views(&a, &source, "A3", 9)
            .expect("individual annotated views fit A3");
        assert!(sheet_fit::inside_frames(&a, &split));
        assert!(!split.sheets.is_empty());
        assert!(split.views.iter().all(|v| v.scale == 5.));
        assert!(
            split.views.iter().any(|v| v.id == "v:front" && v.sheet > 1)
                || split.views.iter().any(|v| v.id == "v:plan" && v.sheet > 1)
        );
        assert_eq!(source.dimensions.len(), split.dimensions.len());
        for old in &source.dimensions {
            let new = split.dimensions.iter().find(|d| d.id == old.id).unwrap();
            assert_eq!(new.view, old.view);
            assert_eq!(new.state, old.state);
            assert_eq!(new.measurements, old.measurements);
            if let (Some(a), Some(b)) = (&old.placed, &new.placed) {
                let delta = crate::placement_intent::anchor_delta(&source, &split.views, &old.view)
                    .unwrap();
                for (k, shift) in delta.iter().enumerate() {
                    assert!((a.label_at[k] + shift - b.label_at[k]).abs() < 1e-9);
                }
                for (a, b) in a.lines.iter().zip(&b.lines) {
                    for j in 0..2 {
                        for k in 0..2 {
                            assert!((a[j][k] + delta[k] - b[j][k]).abs() < 1e-9);
                        }
                    }
                }
            } else {
                assert_eq!(old.placed.is_some(), new.placed.is_some());
            }
        }
    }

    #[test]
    fn clipping_rejects_a_candidate_even_without_any_reported_problems() {
        let a = fixture();
        let p = model::plan_automatic(&a, &Spec::default()).unwrap();
        let mut clipped = p.clone();
        clipped.problems.clear();
        clipped.views[0].at[0] += clipped.sheet.page[0];
        assert!(!sheet_fit::inside_frames(&a, &clipped));
        assert!(usable(&a, &clipped, &p, 0.).is_err());
        let mut clipped = p.clone();
        clipped.problems.clear();
        let dimension = clipped
            .dimensions
            .iter_mut()
            .find_map(|d| d.placed.as_mut())
            .unwrap();
        dimension.label_box[2] += clipped.sheet.page[0];
        assert!(!sheet_fit::inside_frames(&a, &clipped));
        assert!(usable(&a, &clipped, &p, 0.).is_err());
    }

    #[test]
    fn a_renderer_trimmed_detail_marker_does_not_pass_the_frame_gate() {
        let a = fixture();
        let mut p = model::plan_automatic(&a, &Spec::default()).unwrap();
        assert!(sheet_fit::inside_frames(&a, &p));
        let mut detail = p.views.iter().find(|v| v.id == "v:front").unwrap().clone();
        detail.id = "v:detail_a".into();
        detail.detail = Some(crate::detail::Detail {
            label: "A".into(),
            axis: 0,
            source_view: "v:front".into(),
            source_cut: None,
            kind: "feature".into(),
            bounds: a.envelope,
            marked_bounds: [[-1000.; 3], [1000.; 3]],
            dimensions: vec![],
            scale: 1.,
            authored: false,
            partial_profile: false,
        });
        p.views.push(detail);
        p.problems.clear();
        assert!(!sheet_fit::inside_frames(&a, &p));
    }

    #[test]
    fn route_quality_measures_runs_on_their_carrying_sheet_only() {
        let mut a = fixture();
        let mut p = model::plan_automatic(&a, &Spec::default()).unwrap();
        a.edge_ink = None;
        let mut linear = p
            .dimensions
            .iter()
            .find(|d| d.placed.is_some())
            .unwrap()
            .clone();
        linear.id = "linear".into();
        linear.view = "v:front".into();
        linear.kind = "linear".into();
        let ink = linear.placed.as_mut().unwrap();
        ink.lines = vec![
            [[20., 20.], [20., 50.]],
            [[30., 20.], [30., 50.]],
            [[20., 40.], [30., 40.]],
        ];
        ink.arrows = vec![[[20., 40.], [23., 40.]], [[30., 40.], [27., 40.]]];
        let mut callout = linear.clone();
        callout.id = "callout".into();
        callout.kind = "callout".into();
        callout.view = "v:plan".into();
        let ink = callout.placed.as_mut().unwrap();
        ink.lines = vec![[[20.1, 22.], [20.1, 35.]], [[20.1, 35.], [35., 35.]]];
        ink.arrows.clear();
        p.dimensions = vec![linear, callout];
        p.views.retain(|v| v.id == "v:front" || v.id == "v:plan");
        p.views.iter_mut().find(|v| v.id == "v:plan").unwrap().sheet = 2;
        assert!(crate::dims::sheet_route_limits(&a, &p).is_empty());
        p.views.iter_mut().find(|v| v.id == "v:plan").unwrap().sheet = 1;
        let measured = crate::dims::sheet_route_limits(&a, &p);
        assert!(measured.contains(&("leader_ink_run".into(), vec!["callout".into()])));
        p.dimensions[1].placed.as_mut().unwrap().lines =
            vec![[[20.1, 22.], [20.1, 23.]], [[20.1, 23.], [35., 23.]]];
        assert!(crate::dims::sheet_route_limits(&a, &p).is_empty());
    }

    #[test]
    fn an_inherited_feature_clearance_does_not_force_a_new_enlargement() {
        let mut a = fixture();
        let mut p = model::plan_automatic(&a, &Spec::default()).unwrap();
        p.dimensions.clear();
        p.sheet.scale_factor = 0.2;
        a.features.clear();
        a.envelope = [[0., 0., 0.], [25., 25., 25.]];
        assert!(sheet_fit::min_geometry_scale(&a) > p.sheet.scale_factor);
        assert_eq!(readable_floor(&a, &p, &Spec::default()), 0.2);
        let spec: Spec =
            serde_json::from_value(json!({"sheets":{"smallest_scale":"1:1"}})).unwrap();
        assert_eq!(readable_floor(&a, &p, &spec), 1.);
    }

    #[test]
    fn a_larger_readable_reference_is_not_newly_reduced_to_the_absolute_floor() {
        let a = fixture();
        let mut p = model::plan_automatic(&a, &Spec::default()).unwrap();
        p.dimensions.clear();
        p.sheet.scale_factor = 0.5;
        assert_eq!(candidate_floor(&a, &p, sheet_fit::ABSOLUTE_FLOOR), 0.2);
        p.sheet.scale_factor = sheet_fit::ABSOLUTE_FLOOR;
        assert_eq!(
            candidate_floor(&a, &p, sheet_fit::ABSOLUTE_FLOOR),
            sheet_fit::ABSOLUTE_FLOOR
        );
    }

    #[test]
    fn requests_follow_both_soft_preferences_then_the_hard_limit() {
        assert_eq!(
            requests(&Spec::default()),
            vec![
                ("A4", 1),
                ("A3", 1),
                ("A3", 2),
                ("A2", 1),
                ("A2", 2),
                ("A1", 1),
                ("A1", 2),
                ("A0", 1),
                ("A0", 2),
                ("A0", 3),
                ("A0", 4),
                ("A0", 5),
                ("A0", 6),
                ("A0", 7),
                ("A0", 8),
                ("A0", 9)
            ]
        );
        let spec: Spec = serde_json::from_value(json!({"sheet":{"preferred_max_size":"A4","preferred_max_sheets":3},"sheets":{"max":2}})).unwrap();
        assert_eq!(
            requests(&spec),
            vec![
                ("A4", 1),
                ("A4", 2),
                ("A3", 1),
                ("A3", 2),
                ("A2", 1),
                ("A2", 2),
                ("A1", 1),
                ("A1", 2),
                ("A0", 1),
                ("A0", 2)
            ]
        );
        let spec: Spec = serde_json::from_value(json!({"sheet":{"preferred_max_size":"A2","preferred_max_sheets":1},"sheets":{"max":3}})).unwrap();
        assert_eq!(
            requests(&spec),
            vec![
                ("A4", 1),
                ("A3", 1),
                ("A2", 1),
                ("A1", 1),
                ("A0", 1),
                ("A0", 2),
                ("A0", 3)
            ]
        );
    }

    #[test]
    fn unreleased_cap_is_unknown_and_preferred_count_must_be_positive() {
        assert!(
            serde_json::from_value::<Spec>(json!({"sheet":{"max_size":"A3"}}))
                .unwrap_err()
                .to_string()
                .contains("unknown field")
        );
        assert!(
            serde_json::from_value::<Spec>(json!({"sheet":{"preferred_max_sheets":0}})).is_err()
        );
        assert!(
            serde_json::from_value::<Spec>(json!({"sheet":{"preferred_max_sheets":-1}})).is_err()
        );
        assert!(
            serde_json::from_value::<Spec>(json!({"sheet":{"preferred_max_sheets":100}})).is_ok()
        );
    }

    #[test]
    fn removed_printer_is_refused_with_migration_guidance() {
        for value in ["A4", "A3", "A2"] {
            let error =
                serde_json::from_value::<Spec>(json!({"sheet":{"preferred_printer":value}}))
                    .unwrap_err()
                    .to_string();
            for message in [
                "unknown field",
                "preferred_printer",
                "sheet/preferred_max_size",
                "A4 printer",
                "A3 printer",
            ] {
                assert!(error.contains(message), "{error}");
            }
        }
        let error = model::edit(
            &Spec::default(),
            &json!([{"op":"set", "path":"sheet/preferred_printer", "value":"A4"}]),
        )
        .unwrap_err();
        assert!(error.message.contains("sheet/preferred_max_size"));
    }

    fn assert_passthrough(value: serde_json::Value) {
        let a = fixture();
        let s: Spec = serde_json::from_value(value).unwrap();
        let mut b = model::plan_automatic(&a, &s).unwrap();
        // Public planning attaches sheet furniture and retained-layout constraints after paper
        // selection.
        // Compare the complete plans after the same offer finalization, preserving
        // the passthrough check for every drawing field and all remedy metadata.
        crate::sheets::furnish(&mut b);
        crate::fixes::retain_local_layout(&mut b);
        crate::dims::callout_routes::prefer_interior(&a, &s, &mut b, None);
        crate::dims::callout_routes::finish(&a, &s, &mut b);
        crate::dims::contacts::report(&a, &mut b);
        model::note_final_conflicts(&mut b);
        b.record_callout_offsets();
        crate::stable_ids::migrate(&s, &a).unwrap().report(&mut b);
        let p = model::plan_recovered(&a, &s).unwrap();
        assert!(p.sheet_candidates.is_empty());
        assert_eq!(
            serde_json::to_value(p).unwrap(),
            serde_json::to_value(b).unwrap()
        );
    }

    #[test]
    fn explicit_size_keeps_the_original_path() {
        assert_passthrough(json!({"sheet":{"size":"A2"}}));
    }

    #[test]
    fn explicit_scale_is_passed_through() {
        assert_passthrough(json!({"sheet":{"scale":"1:2"}}));
    }

    #[test]
    fn kept_layout_wins_over_both_automatic_preferences_and_their_edits() {
        let a = fixture();
        let spec: Spec = serde_json::from_value(json!({
            "sheet":{"size":"A2","scale":"1:1","keep_layout":true},
            "sheets":{"max":1}
        }))
        .unwrap();
        for spec in [
            spec.clone(),
            model::edit(
                &spec,
                &json!([
                    {"op":"set","path":"sheet/preferred_max_size","value":"A4"},
                    {"op":"set","path":"sheet/preferred_max_sheets","value":1}
                ]),
            )
            .unwrap(),
        ] {
            assert_eq!(spec.sheet.keep_layout, Some(true));
            let plan = model::plan_recovered(&a, &spec).unwrap();
            assert_eq!(
                (plan.sheet.size.as_str(), plan.sheet.scale.as_str()),
                ("A2", "1:1")
            );
            assert!(plan.sheets.is_empty());
            assert!(plan.sheet_candidates.is_empty());
            assert!(
                !plan
                    .problems
                    .iter()
                    .any(|p| p.code == "sheet_preference_exceeded")
            );
        }
    }

    #[test]
    fn explicit_sheet_limit_stays_hard_with_soft_paper_preferences() {
        for max in [1, 2] {
            let spec: Spec = serde_json::from_value(
                json!({"sheet":{"preferred_max_size":"A4"}, "sheets":{"max":max}}),
            )
            .unwrap();
            let p = model::plan_recovered(&fixture(), &spec).unwrap();
            assert_eq!(p.sheet.size, "A4");
            assert!(p.sheets.len() < max as usize);
            assert!(!p.sheet_candidates.is_empty());
        }
    }

    #[test]
    fn retained_candidates_respect_a_lowered_sheet_limit() {
        let Some(a) = corpus("gramel/string_post.step") else {
            return;
        };
        let mut spec = inspection_spec("A4");
        spec.sheets.as_mut().unwrap().max = Some(3);
        crate::planning::with_retained(&a, || model::plan_recovered(&a, &spec)).unwrap();
        for max in [2, 1] {
            spec.sheets.as_mut().unwrap().max = Some(max);
            let warm =
                crate::planning::with_retained(&a, || model::plan_recovered(&a, &spec)).unwrap();
            let cold = crate::planning::isolated(&a, || model::plan_recovered(&a, &spec)).unwrap();
            assert!(warm.sheets.len() < max as usize);
            assert_eq!(
                serde_json::to_value(warm).unwrap(),
                serde_json::to_value(cold).unwrap()
            );
        }
    }

    #[test]
    fn largest_live_scale_keeps_the_actual_base_choice_in_its_basis() {
        let Some(a) = corpus("mfcadpp/10146.step") else {
            return;
        };
        let p = model::plan_recovered(&a, &Spec::default()).unwrap();
        assert_eq!(
            (
                p.sheet.size.as_str(),
                p.sheet.scale.as_str(),
                p.sheets.len()
            ),
            ("A4", "2:1", 0)
        );
        assert!(
            p.sheet
                .basis
                .contains("base choice before scale maximisation A4 at 1:1")
        );
        assert_eq!(p.sheet_candidates.len(), 1);
        assert!(p.sheet_candidates[0].outcome.contains("usable at"));
        assert!(
            !p.problems
                .iter()
                .any(|p| p.code == "label_section_furniture_overlap")
        );
        let mut audited = p.clone();
        crate::dims::contacts::report(&a, &mut audited);
        assert!(
            !audited
                .problems
                .iter()
                .any(|p| p.code == "label_section_furniture_overlap"),
            "the moved section arrow must be physically clear"
        );
    }

    #[test]
    fn validates_preferred_max_size_in_documents_and_typed_specs() {
        assert!(
            serde_json::from_value::<Spec>(json!({"sheet":{"preferred_max_size":"A5"}})).is_err()
        );
        let mut s = Spec::default();
        s.sheet.preferred_max_size = Some("A5".into());
        assert!(
            model::plan_recovered(&fixture(), &s)
                .unwrap_err()
                .message
                .contains("preferred_max_size")
        );
    }

    #[test]
    fn enlarged_nested_pack_has_no_drawn_leader_centreline_warning() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/assembly/pack-nested.step.gz");
        let (part, analysis) = model::analyse_native(&path).unwrap();
        let plan = model::plan_recovered(&analysis, &Spec::default()).unwrap();
        assert_eq!(
            (plan.sheet.size.as_str(), plan.sheet.scale.as_str()),
            ("A4", "2:1")
        );
        let font = crate::text::Font::new(crate::api::MONO.to_vec()).unwrap();
        let drawing = model::render(&part, &analysis, &plan, &font).unwrap();
        assert!(
            !crate::lint::structural::check(&drawing)
                .iter()
                .any(|p| p.code == "leader_centerline_overlap")
        );
    }

    #[test]
    fn isolated_extension_exception_does_not_excuse_other_new_warnings() {
        let a = fixture();
        let reference = model::plan_recovered(&a, &Spec::default()).unwrap();
        for code in [
            "leader_through_feature",
            "extension_through_feature",
            "label_section_furniture_overlap",
        ] {
            let mut candidate = reference.clone();
            candidate.problems.push(model::Problem {
                code: code.into(),
                severity: "warning".into(),
                subjects: vec!["new:annotation".into(), "new:feature".into()],
                ..Default::default()
            });
            let refused =
                usable_with_base_contacts(&a, &candidate, &reference, 0.1, Some(&candidate), true)
                    .unwrap_err();
            assert!(refused.contains(code), "{refused}");
        }
    }

    #[test]
    fn retaining_the_base_does_not_add_or_duplicate_recovery_findings() {
        let a = fixture();
        let baseline = model::plan_recovered(&a, &Spec::default()).unwrap();
        for existing in [false, true] {
            let mut reference = baseline.clone();
            if existing {
                reference.problems.push(model::Problem {
                    id: "p:old-recovery".into(),
                    code: "layout_recovery_exhausted".into(),
                    severity: "warning".into(),
                    message: "An existing diagnosis must be preserved exactly.".into(),
                    subjects: vec!["sheet".into()],
                    ..Default::default()
                });
            }
            let expected = reference.problems.clone();
            let selected = retained_base(
                &a,
                baseline.clone(),
                reference,
                Vec::new(),
                Vec::new(),
                vec!["larger preferred scale refused".into()],
            )
            .unwrap();
            assert_eq!(selected.problems, expected);
            assert_eq!(
                (selected.sheet.size, selected.sheet.scale),
                (baseline.sheet.size.clone(), baseline.sheet.scale.clone())
            );
        }
    }

    #[test]
    fn tolerance_labels_that_add_warnings_use_full_selection() {
        let a = fixture();
        let baseline = model::plan_recovered(&a, &Spec::default()).unwrap();
        let mut spec = Spec::default();
        for d in baseline
            .dimensions
            .iter()
            .filter(|d| d.kind == "linear" && d.placed.is_some())
        {
            spec.dimensions.entry(d.id.clone()).or_default().tolerance =
                Some("±0.123456789123456789".into());
        }
        let retained = crate::planning::with(&a, || {
            let plan = replay_pins(&a, &spec, &Spec::default(), baseline.clone()).unwrap();
            let mut plan = model::finish_presentation(&a, &spec, plan).unwrap();
            model::finish_selected(&a, &mut plan);
            plan
        });
        let warnings = new_tolerance_warnings(&a, &retained, &baseline);
        assert!(
            !warnings.is_empty(),
            "the enlarged labels must fail the retained frame"
        );
        let selected = model::plan_recovered(&a, &spec).unwrap();
        assert!(
            selected
                .sheet
                .basis
                .contains("full paper/scale selection used"),
            "{}",
            selected.sheet.basis
        );
        assert_eq!(warnings, BTreeSet::from(["page_fit_uncertain".into()]));
        assert_eq!(
            (retained.sheet.size.as_str(), retained.sheet.scale.as_str()),
            ("A4", "2:1")
        );
        assert_eq!(
            (selected.sheet.size.as_str(), selected.sheet.scale.as_str()),
            ("A4", "1:1")
        );
        assert!(model::finished_items_fit(&a, &selected));
        assert!(new_tolerance_warnings(&a, &selected, &baseline).is_empty());
        assert!(model::carries_required(&baseline, &selected));
        assert_eq!(selected.spec, spec);
    }

    #[test]
    fn tolerance_only_edits_retain_the_canonical_paper_and_scale() {
        let a = fixture();
        crate::planning::with_retained(&a, || {
            let baseline = model::plan_recovered(&a, &Spec::default()).unwrap();
            let id = baseline
                .dimensions
                .iter()
                .find(|d| d.kind == "linear" && d.placed.is_some())
                .unwrap()
                .id
                .clone();
            let mut spec = Spec::default();
            spec.dimensions.entry(id.clone()).or_default().tolerance = Some("±0.1".into());
            let edited = model::plan_recovered(&a, &spec).unwrap();
            assert_eq!(
                (
                    edited.sheet.size.as_str(),
                    edited.sheet.scale.as_str(),
                    edited.sheets.len()
                ),
                (
                    baseline.sheet.size.as_str(),
                    baseline.sheet.scale.as_str(),
                    baseline.sheets.len()
                )
            );
            assert!(
                edited
                    .sheet
                    .basis
                    .contains("retained annotation reference:")
            );
            assert!(
                !edited
                    .sheet
                    .basis
                    .contains("full paper/scale selection used")
            );
            assert!(new_tolerance_warnings(&a, &edited, &baseline).is_empty());
            assert_eq!(edited.spec, spec);
            assert!(
                edited
                    .dimensions
                    .iter()
                    .find(|d| d.id == id)
                    .unwrap()
                    .label
                    .contains("±0.1")
            );
            assert!(model::carries_required(&baseline, &edited));
        });
    }

    #[test]
    fn only_new_code_and_subject_pairs_fail() {
        let a = fixture();
        let mut p = model::plan_automatic(&a, &Spec::default()).unwrap();
        p.problems = vec![model::Problem {
            code: "annotation_overlap".into(),
            subjects: vec!["b".into(), "a".into()],
            ..Default::default()
        }];
        let b = failures(&a, &p, 0.1);
        p.problems[0].subjects.reverse();
        assert!(failures(&a, &p, 0.1).difference(&b).next().is_none());
        p.problems[0].subjects.push("c".into());
        assert_eq!(failures(&a, &p, 0.1).difference(&b).count(), 1);
        p.problems[0].code = "features_not_recognised".into();
        assert!(failures(&a, &p, 0.1).is_empty());
        p.problems[0].code = "layout_recovery_exhausted".into();
        p.problems[0].severity = "info".into();
        assert!(failures(&a, &p, 0.1).is_empty());
        p.problems[0].severity = "warning".into();
        assert!(!failures(&a, &p, 0.1).is_empty());

        assert!(
            failures(&a, &p, p.sheet.scale_factor * 2.0)
                .iter()
                .any(|(code, _)| code == "legibility_floor_breached")
        );
    }
    #[test]
    fn view_strokes_must_clear_the_frame() {
        let a = fixture();
        let mut p = model::plan_automatic(&a, &Spec::default()).unwrap();
        let original = failures(&a, &p, 0.1);
        let first = sheet_fit::footprints(&a, &p)[0];
        p.views[0].at[0] += layout::margin() - first[0];
        let changed = failures(&a, &p, 0.1);
        assert!(
            changed
                .difference(&original)
                .any(|(code, subjects)| code == "annotation_off_sheet"
                    && subjects == std::slice::from_ref(&p.views[0].id))
        );
    }
}

#[cfg(test)]
mod compact_sheet_regressions {
    use crate::model::{self, Plan, Spec};
    use std::path::Path;

    fn fixture(file: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(file)
    }

    fn selected(file: &str, size: &str, scale: &str) -> Plan {
        let a = model::analyse_native(&fixture(file)).unwrap().1;
        // These regressions pin ISO sheets and metric scale/label recipes.
        let spec = Spec {
            units: crate::units::Units::Mm,
            ..Spec::default()
        };
        let p = model::plan_recovered(&a, &spec).unwrap();
        assert_eq!(
            (p.sheet.size.as_str(), p.sheet.scale.as_str()),
            (size, scale),
            "{}",
            p.sheet.basis
        );
        assert!(
            model::findings(&p).clean(),
            "{:?}",
            model::hard_layout_codes(&p)
        );
        assert!(model::finished_sheets_fit(&a, &p));
        assert_eq!(model::undrawn_gdt(&p), 0);
        p
    }

    fn assert_narrow_passes(file: &str, size: &str, scale: &str, expected: usize) {
        let a = model::analyse_native(&fixture(file)).unwrap().1;
        let spec = Spec {
            units: crate::units::Units::Mm,
            ..Spec::default()
        };
        let (p, second_passes) =
            crate::planning::count_narrow_passes(|| model::plan_recovered(&a, &spec).unwrap());
        assert_eq!(
            (p.sheet.size.as_str(), p.sheet.scale.as_str()),
            (size, scale)
        );
        assert!(p.sheets.is_empty());
        assert_eq!(second_passes, expected);
    }

    #[test]
    fn hopeless_smaller_paper_plans_once() {
        assert_narrow_passes(
            "samples/specify-0.1.4-plate-plus-minus.step.gz",
            "A3",
            "1:2",
            0,
        );
    }

    #[test]
    fn narrowing_winner_plans_twice_and_keeps_smaller_paper() {
        assert_narrow_passes("pmi/step/nist_ctc_02_asme1_ap242-e2.stp.gz", "A2", "1:5", 1);
    }

    #[test]
    fn ctc01_measured_lanes_fit_a3_at_one_to_five() {
        selected("pmi/step/nist_ctc_01_asme1_ap242-e1.stp.gz", "A3", "1:5");
    }

    #[test]
    fn ctc03_profile_frames_clear_each_others_leaders_on_a3() {
        let p = selected("sheet-policy/nist_ctc_03_asme1_ap242.stp.gz", "A3", "1:5");
        assert!(
            !p.problems
                .iter()
                .any(|q| q.code == "annotation_ink_overlap")
        );
    }

    #[test]
    fn ftc07_stays_on_a2_at_one_to_two_below_the_fill_band() {
        selected("pmi/step/nist_ftc_07_asme1_ap242-e2.stp.gz", "A2", "1:2");
    }

    #[test]
    fn stc07_stays_on_a2_at_one_to_two_below_the_fill_band() {
        selected(
            "sheet-policy/nist_stc_07_asme1_ap242-e3.stp.gz",
            "A2",
            "1:2",
        );
    }

    #[test]
    fn shf08_hole_leaves_the_near_side_on_a4_at_two_to_one() {
        let path = fixture("sheet-policy/shf08.step.gz");
        let (_, a) = model::analyse_native(&path).unwrap();
        let spec = serde_json::from_value(serde_json::json!({
            "schema": model::SPEC_SCHEMA,
            "units": "mm",
            "sheet": {"size": "A4", "scale": "2:1"}
        }))
        .unwrap();
        let p = model::plan_recovered(&a, &spec).unwrap();
        assert_eq!(
            (p.sheet.size.as_str(), p.sheet.scale.as_str()),
            ("A4", "2:1")
        );
        assert!(
            model::findings(&p).clean(),
            "{:?}",
            model::hard_layout_codes(&p)
        );
        assert!(model::finished_sheets_fit(&a, &p));
        assert_eq!(model::undrawn_gdt(&p), 0);
        assert_near_side_hole(&p);
        assert!(!p.dimensions.iter().any(|d| {
            d.kind == "callout"
                && d.measurements
                    .iter()
                    .any(|m| m.parameter == crate::dims::PROFILE_ANGLE)
        }));
    }

    fn assert_near_side_hole(p: &Plan) {
        let id = "d:f:hole:f28/bore.diameter";
        assert!(!p.problems.iter().any(|q| matches!(
            q.code.as_str(),
            "leader_across_view" | "leader_through_feature"
        ) && q.subjects.iter().any(|s| s == id)));
        let d = p.dimensions.iter().find(|d| d.id == id).unwrap();
        let shaft = d.placed.as_ref().unwrap().lines[0];
        assert!((shaft[1][0] - shaft[0][0]).hypot(shaft[1][1] - shaft[0][1]) < 20.0);
    }

    #[test]
    fn shf08_states_located_profile_angles_to_the_virtual_sharp() {
        let path = fixture("sheet-policy/shf08.step.gz");
        let (part, a) = model::analyse_native(&path).unwrap();
        let spec = serde_json::from_value(serde_json::json!({
            "schema": model::SPEC_SCHEMA,
            "units": "mm",
            "sheet": {"size": "A3", "scale": "2:1"}
        }))
        .unwrap();
        let p = model::plan_recovered(&a, &spec).unwrap();
        assert_eq!(
            (p.sheet.size.as_str(), p.sheet.scale.as_str()),
            ("A3", "2:1")
        );
        assert!(
            model::findings(&p).clean(),
            "{:?}",
            model::hard_layout_codes(&p)
        );
        assert!(model::finished_sheets_fit(&a, &p));
        assert_eq!(model::undrawn_gdt(&p), 0);
        assert_near_side_hole(&p);
        let measured: Vec<_> = p
            .dimensions
            .iter()
            .filter(|d| {
                d.measurements
                    .iter()
                    .any(|m| m.parameter == crate::dims::PROFILE_ANGLE)
            })
            .collect();
        assert_eq!(measured.len(), 2);
        assert!(
            measured
                .iter()
                .all(|d| d.kind == "angular" && d.placed.is_some()),
            "{measured:?}"
        );
        let rounded = measured
            .iter()
            .find(|d| d.label.contains("39.180°"))
            .unwrap();
        let view = p.views.iter().find(|v| v.id == rounded.view).unwrap();
        let camera = crate::haecceity::hlr::View::new(view.direction, view.up).unwrap();
        let (_, centre) = model::extent(&a, &camera);
        let page = |point| {
            let projected = camera.map(point);
            [0, 1].map(|k| view.at[k] + view.scale * (projected[k] - centre[k]))
        };
        let witnesses = &rounded.placed.as_ref().unwrap().lines[..2];
        let reaches = |[m, n]: [[f64; 2]; 2], q: [f64; 2]| {
            let [dx, dy] = [n[0] - m[0], n[1] - m[1]];
            let [x, y] = [q[0] - m[0], q[1] - m[1]];
            (dx * y - dy * x).abs() < 1e-5
                && x * dx + y * dy >= -1e-6
                && (x - dx) * dx + (y - dy) * dy <= 1e-6
        };
        let corners = crate::lint::profile_angles::requirements(&a);
        assert!(corners.iter().any(|c| c.virtual_vertex
            && rounded.measurements.iter().any(|m| m.feature == c.feature)
            && witnesses.iter().all(|w| reaches(*w, page(c.vertex)))));
        let font =
            crate::text::Font::new(include_bytes!("../fonts/IBMPlexMono-Regular.ttf").to_vec())
                .unwrap();
        let drawings = model::render_sheets(&part, &a, &p, &font).unwrap();
        let marks: Vec<_> = drawings.iter().flat_map(crate::lint::marks).collect();
        let angles = marks
            .iter()
            .filter(|m| m.text.contains("161.681°"))
            .flat_map(|m| &m.claims)
            .filter(|c| c.parameter == crate::dims::PROFILE_ANGLE)
            .map(|c| &c.feature)
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(angles.len(), 2);
        assert_eq!(model::angular_losses(&p), 0, "{}", p.sheet.basis);
        assert!(
            !crate::lint::lint_sheets(&a, &drawings)
                .iter()
                .any(|i| matches!(
                    i.code.as_str(),
                    "angular_requirement_missing" | "profile_corner_unlocated"
                ))
        );

        let mut automatic = spec.clone();
        automatic.sheet.size = None;
        automatic.sheet.scale = None;
        let recovered = super::select(&a, &automatic).unwrap();
        assert_eq!(
            (
                recovered.sheet.size.as_str(),
                recovered.sheet.scale.as_str()
            ),
            ("A3", "2:1")
        );
        let neighbour = recovered
            .sheet_candidates
            .iter()
            .find(|candidate| candidate.size == "A3")
            .unwrap();
        assert_eq!(neighbour.scales, ["2:1"], "{}", recovered.sheet.basis);
    }

    #[test]
    fn gantry_plate_uses_two_to_one_without_new_layout_warnings() {
        let file = fixture("sheet-policy/gantry-plate.step.gz");
        let spec = serde_json::from_value(serde_json::json!({
            "schema": "draftwright.spec/2",
            "sheet": {"title": {"title": "Gantry plate 20 mm V-slot", "number": "FC-GANTRY-PLATE"}}
        }))
        .unwrap();
        let features = crate::api::Features::Native;
        let plan = crate::api::plan_from(&file, features, &spec).unwrap();
        assert_eq!(plan.sheet.scale, "2:1", "{}", plan.sheet.basis);
        assert!(matches!(plan.sheet.size.as_str(), "A4" | "A3"));
        let review = crate::api::review_from(&file, features, &spec).unwrap();
        // The alpha.2 drawing had ten extension-through-feature warnings.
        let warnings: Vec<_> = review
            .problems
            .iter()
            .filter(|q| {
                q.severity == "warning"
                    && (super::layout_problem(q) || q.code == "extension_through_feature")
            })
            .collect();
        assert!(warnings.len() <= 10, "{warnings:?}");
        assert!(
            warnings
                .iter()
                .all(|q| q.code == "extension_through_feature"),
            "{warnings:?}"
        );
        assert!(
            !review
                .structural
                .iter()
                .any(|q| q.code == "annotation_ink_overlap")
        );
    }

    #[test]
    fn ftc08_keeps_its_inch_hole_table_and_avoids_shared_dimension_lines() {
        let file = fixture("sheet-policy/nist_ftc_08_asme1_ap242-e2.stp.gz");
        let spec = serde_json::from_value(serde_json::json!({
            "schema": "draftwright.spec/2",
            "sheet": {"title": {"title": "NIST FTC-08", "number": "NIST-FTC-08"}}
        }))
        .unwrap();
        let (part, analysis) = model::analyse_native(&file).unwrap();
        let plan = model::plan_recovered(&analysis, &spec).unwrap();
        assert_eq!(plan.sheet.units, crate::units::Units::In);
        assert!(matches!(
            plan.sheet.size.as_str(),
            "ANSI C" | "ANSI D" | "ANSI E"
        ));
        let table = plan
            .hole_tables
            .iter()
            .chain(&plan.hole_table)
            .find(|t| t.rows.len() == 21)
            .expect("the 21-row table is installed");
        assert!(!table.blocks.is_empty());
        assert!(table.blocks.iter().all(|b| b.placed.is_some()));
        for row in &table.rows {
            let id = format!("{}/tag/{}", table.id, row.tag);
            assert!(
                plan.balloons.iter().any(|b| {
                    b.id == id
                        && b.certifying
                        && b.features.contains(&row.feature)
                        && b.state == crate::items::State::Shown
                }),
                "missing drawn tag for {}",
                row.feature
            );
        }
        let font =
            crate::text::Font::new(include_bytes!("../fonts/IBMPlexMono-Regular.ttf").to_vec())
                .unwrap();
        let drawings = model::render_sheets(&part, &analysis, &plan, &font).unwrap();
        assert!(
            !plan
                .problems
                .iter()
                .chain(drawings.iter().flat_map(|d| &d.problems))
                .any(|q| q.code == "dimension_line_shared" || q.code == "hole_table_unavailable")
        );
        assert!(
            !crate::lint::lint_sheets(&analysis, &drawings)
                .iter()
                .any(|q| q.code == "angular_requirement_unverifiable")
        );
    }

    fn corpus_analysis(file: &str) -> Option<model::Analysis> {
        let root = std::env::var_os("DRAFTWRIGHT_CORPUS")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|h| Path::new(&h).join("repos/quiddity/tests/corpus"))
            });
        let Some(root) = root.filter(|p| p.is_dir()) else {
            assert!(
                std::env::var_os("DRAFTWRIGHT_CORPUS_REQUIRED").is_none_or(|v| v != "1"),
                "required corpus missing"
            );
            return None;
        };
        Some(model::analyse_native(&root.join(file)).unwrap().1)
    }

    #[test]
    fn a4_measured_packing_keeps_10033_leaders_off_extensions() {
        let Some(a) = corpus_analysis("mfcadpp/10033.step") else {
            return;
        };
        let p = model::plan_recovered(&a, &Spec::default()).unwrap();
        assert_eq!(p.sheet.size, "A4");
        assert!(model::findings(&p).clean());
        assert!(model::finished_sheets_fit(&a, &p));
        assert!(crate::dims::leader_on_extension(&p.dimensions).is_empty());
        assert!(
            !p.problems
                .iter()
                .any(|q| q.code == "annotation_leader_crossing")
        );
    }

    #[test]
    fn a4_measured_packing_keeps_10163_holes_on_practical_paper() {
        let Some(a) = corpus_analysis("mfcadpp/10163.step") else {
            return;
        };
        // Its through hexagon's callout and centre (#661) widen the plan's left band past what
        // the reserved-footprint estimate allows on A4, so the default is A3 at the same scale.
        let p = model::plan_recovered(&a, &Spec::default()).unwrap();
        assert_eq!(
            (p.sheet.size.as_str(), p.sheet.scale.as_str()),
            ("A3", "1:1")
        );
        assert!(model::findings(&p).clean());
        assert!(model::finished_sheets_fit(&a, &p));
        // Without the hexagon the measured packing still keeps the holes on A4.
        let a = super::without_hexagons(a);
        let p = model::plan_recovered(&a, &Spec::default()).unwrap();
        assert_eq!(p.sheet.size, "A4");
        assert!(p.sheet.scale_factor >= 1.0);
        assert!(model::findings(&p).clean());
        assert!(model::finished_sheets_fit(&a, &p));
    }

    #[test]
    fn ftc06_auxiliary_section_does_not_rule_out_compact_half_scale() {
        let Some(a) = corpus_analysis("nist/nist_ftc_06_asme1_rd.stp") else {
            return;
        };
        let spec = Spec {
            units: crate::units::Units::Mm,
            ..Spec::default()
        };
        let p = model::plan_recovered(&a, &spec).unwrap();
        assert_eq!(
            (p.sheet.size.as_str(), p.sheet.scale.as_str()),
            ("A2", "1:2")
        );
        assert!(
            p.sheets.is_empty(),
            "compact FTC-06 must remain on one sheet"
        );
        assert!(model::findings(&p).clean());
        assert!(model::finished_sheets_fit(&a, &p));
    }
}
