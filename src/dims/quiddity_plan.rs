//! The adapter to quiddity's dimensioning planner (`quiddity::dimensioning`, #578): the
//! planner's input for a part, built once when the part is recognised and stored in the
//! Analysis; at plan time its draft-angle limit set by the part's process and its datums by the
//! Analysis's PMI; and draftwright's feature IDs for the features the planner names.
//!
//! The stored input is a second record of the recognition the Analysis's features come from,
//! so it is keyed by that recognition (the file, part and quiddity fingerprints) and by the
//! quiddity that built it: an input of another key is refused ([`stale`]), never planned.

use crate::model::{Analysis, Binding, PlannerInput, Spec};
use crate::pmi::{Category, Reading};
use crate::process::{self, Process};
use haecceity::Part;
use quiddity::dimensioning::{Datum, Input, Kind, Policy, Required};
use sha2::{Digest, Sha256};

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

/// The key of the recognition an input is built from: the file and part *binding* names, and
/// quiddity's *fingerprints* of its recognition. Spec corrections change the Analysis's
/// features, not these, so a corrected Analysis keeps its input.
fn recognition_key(binding: &Binding, fingerprints: &quiddity::Fingerprints) -> String {
    let mut h = Sha256::new();
    // Invariant: fingerprints are plain data; serialising them performs no I/O and cannot fail.
    h.update(
        serde_json::to_vec(&(
            &binding.source_sha256,
            binding.part_index,
            binding.face_count,
            fingerprints,
        ))
        .unwrap(),
    );
    h.finalize().iter().map(|x| format!("{x:02x}")).collect()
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
        recognition: recognition_key(&a.binding, &recognition.fingerprints),
        refused: built.as_ref().err().cloned(),
        input: built.ok(),
    }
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
    let current = a
        .fingerprints
        .as_ref()
        .map(|f| recognition_key(&a.binding, f));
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
    // Datums are passed through unchanged when they carry no stated plane (as [`datums`]'
    // never do), so the Analysis's current PMI (an authored PMI model's, say) replaces them.
    input.datums = datums(a);
    Some(Ok(input))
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

/// draftwright's feature IDs by their faces, for naming what the planner supports. Used only
/// by tests until a drawing names the planner's holes (#578's hole PRs).
#[cfg(test)]
pub(crate) struct FeatureIds(std::collections::BTreeMap<Vec<usize>, String>);

#[cfg(test)]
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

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
}
