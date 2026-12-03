//! The adapter to quiddity's dimensioning planner (`quiddity::dimensioning`, #578): the
//! planner's input for a part, with its draft-angle limit set by the part's process, and
//! draftwright's feature IDs for the features the planner names.
//!
//! Nothing in the drawing path calls this yet, so it is compiled only for its tests. Building
//! the input repeats quiddity's recognition on the part (quiddity#462), so it is built only
//! where a drawing uses the planner's result: the adoption's later PRs.

use crate::model::{Analysis, Spec};
use crate::pmi::{Category, Reading};
use crate::process::{self, Process};
use haecceity::Part;
use quiddity::dimensioning::{Datum, Input, Policy, Support};
use std::collections::BTreeMap;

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

/// The planner's input for *part*, analysed as *a*, under *spec*'s process.
pub(crate) fn input(part: &Part, a: &Analysis, spec: &Spec) -> Result<Input, String> {
    let process = process::resolve(a.bom.as_ref(), spec).process;
    let mut policy = Policy::default();
    policy.draft_angle_max_deg = draft_angle_max_deg(process);
    Input::from_recognition(part, datums(a), policy)
}

/// draftwright's feature IDs by their faces, for naming what the planner supports.
pub(crate) struct FeatureIds(BTreeMap<Vec<usize>, String>);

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
    pub(crate) fn of(&self, support: &Support) -> Option<&str> {
        let mut faces = support.faces.clone();
        faces.sort_unstable();
        faces.dedup();
        self.0.get(&faces).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            let (part, a) = crate::model::analyse_native(&corpus.join(file)).unwrap();
            let input = input(&part, &a, &Spec::default()).unwrap();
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
        let (part, a) =
            crate::model::analyse_native(&corpus.join("gramel/string_post.step")).unwrap();
        let moulded = Spec {
            process: Some(Process::Moulded),
            ..Spec::default()
        };
        assert_eq!(
            input(&part, &a, &moulded)
                .unwrap()
                .policy
                .draft_angle_max_deg,
            5.
        );
    }

    /// The file's datums reach the planner on the faces its PMI names.
    #[test]
    fn the_planner_gets_the_files_datums() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/pmi/step/bracket_positions.step.gz");
        let (part, a) = crate::model::analyse_native(&path).unwrap();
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
        let input = input(&part, &a, &Spec::default()).unwrap();
        let got: Vec<_> = input
            .datums
            .iter()
            .map(|d| (d.label.clone(), d.faces.clone()))
            .collect();
        assert_eq!(got, expected);
    }
}
