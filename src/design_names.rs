//! The design's own feature names, from the faces' names in the STEP file. A code-first CAD
//! compiler can name each `ADVANCED_FACE` `<feature>.<role>` (`fork_gap.wall_1`, `plate.end`),
//! which says what the designer calls the faces quiddity recognises or leaves unexplained.
//!
//! A name is a reference, never geometry: no feature, size or claim is taken from one. It is
//! used to say which of the design's features a warning is about, and to warn of a named
//! feature the drawing states nothing of (`design_feature_not_stated`).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use haecceity::Part;

use crate::model::{Analysis, Problem};

/// Each named feature's faces, ascending file face indices.
pub type DesignFeatures = BTreeMap<String, Vec<usize>>;

fn identifier(s: &str) -> bool {
    let mut c = s.chars();
    c.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && c.all(|c| c.is_alphanumeric() || c == '_')
}

/// The feature a face name gives: `<feature>.<role>`, each part an identifier. Other names
/// (empty, `NONE`, `Face.1`) are some exporter's, not a design's.
fn feature(name: &str) -> Option<&str> {
    let (feature, role) = name.split_once('.')?;
    (identifier(feature) && role.split('.').all(identifier)).then_some(feature)
}

/// The `ADVANCED_FACE` names in a STEP file's text, by instance id.
fn face_names(text: &str) -> HashMap<u64, &str> {
    const KEY: &str = "ADVANCED_FACE";
    let mut names = HashMap::new();
    for (at, _) in text.match_indices(KEY) {
        // `#12 = ADVANCED_FACE ( 'plate.end' , ...`: the id before, the quoted name after.
        let Some(id) = text[..at]
            .trim_end()
            .strip_suffix('=')
            .map(str::trim_end)
            .and_then(|t| {
                let digits = t.len() - t.bytes().rev().take_while(u8::is_ascii_digit).count();
                t[..digits]
                    .ends_with('#')
                    .then(|| t[digits..].parse().ok())?
            })
        else {
            continue;
        };
        let name = text[at + KEY.len()..]
            .trim_start()
            .strip_prefix('(')
            .and_then(|t| t.trim_start().strip_prefix('\''))
            .and_then(|t| t.split_once('\''));
        if let Some((name, _)) = name {
            names.insert(id, name);
        }
    }
    names
}

/// The design features *bytes*, the file *part* was read from, names on *part*'s faces.
pub fn read(part: &Part, bytes: &[u8]) -> DesignFeatures {
    let text = String::from_utf8_lossy(bytes);
    let names = face_names(&text);
    let mut out = DesignFeatures::new();
    for i in 0..part.faces.len() {
        if let Some(name) = part
            .face_source(i)
            .and_then(|s| names.get(&s.entity))
            .and_then(|n| feature(n))
        {
            out.entry(name.into()).or_default().push(i);
        }
    }
    out
}

/// The design features that have any of *faces*, in name order.
pub fn of<'a>(analysis: &'a Analysis, faces: &[usize]) -> Vec<&'a str> {
    analysis
        .design_features
        .iter()
        .filter(|(_, own)| own.iter().any(|f| faces.contains(f)))
        .map(|(name, _)| name.as_str())
        .collect()
}

/// `` `a` ``, `` `a` and `b` ``, `` `a`, `b` and 3 more``.
pub fn list(names: &[&str]) -> String {
    let quoted: Vec<_> = names.iter().take(3).map(|n| format!("`{n}`")).collect();
    match (names.len(), quoted.as_slice()) {
        (n, [a, b, ..]) if n > 3 => format!("{a}, {b} and {} more", n - 2),
        (_, [rest @ .., last]) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => quoted.concat(),
    }
}

/// A warning for each design feature none of whose faces is *stated* and that no warning in
/// *reported* is already about. A feature partly stated is left alone: a cut that runs into
/// another, or a plate's sides beside its fillets, ordinarily has faces of its own to spare.
pub fn problems(
    analysis: &Analysis,
    stated: &BTreeSet<usize>,
    reported: &[Problem],
) -> Vec<Problem> {
    let said: BTreeSet<&str> = reported
        .iter()
        .flat_map(|p| &p.subjects)
        .map(String::as_str)
        .collect();
    analysis
        .design_features
        .iter()
        .filter(|(_, faces)| {
            !faces
                .iter()
                .any(|f| stated.contains(f) || said.contains(format!("face:{f}").as_str()))
        })
        .map(|(name, faces)| {
            let subjects: Vec<_> = faces.iter().map(|f| format!("face:{f}")).collect();
            Problem {
                id: format!("p:design_feature_not_stated:{name}"),
                code: "design_feature_not_stated".into(),
                severity: "warning".into(),
                message: format!(
                    "The design's feature `{name}` ({}) is not dimensioned: none of its faces belongs to a recognised feature. If it is a hole, boss, turned step, slot or pocket, declare it in the Spec's feature_declarations on its faces (face:<n>); otherwise state it with a note or feature control frame on one of its faces in the Spec's faces, which withdraws this warning.",
                    crate::unexplained::faces_text(faces)
                ),
                subjects,
                refs: vec![format!("design_feature:{name}")],
                ..Default::default()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_feature_and_role_names_are_a_designs() {
        assert_eq!(feature("fork_gap.wall_1"), Some("fork_gap"));
        assert_eq!(feature("plate.edge.left"), Some("plate"));
        for other in ["", "NONE", "Face.1", "part 1.top", "a.", ".end", "3d.top"] {
            assert_eq!(feature(other), None, "{other}");
        }
    }

    #[test]
    fn face_names_are_read_whatever_the_spacing() {
        let names = face_names(
            "#7=ADVANCED_FACE('a.end',(#1),#2,.T.);\n#12 = ADVANCED_FACE ( 'b.side', ( #3 ), #4, .F. );\n#13=ADVANCED_FACE('',(#1),#2,.T.);",
        );
        assert_eq!(names[&7], "a.end");
        assert_eq!(names[&12], "b.side");
        assert_eq!(names[&13], "");
    }

    #[test]
    fn long_lists_are_cut_short() {
        assert_eq!(list(&["a"]), "`a`");
        assert_eq!(list(&["a", "b", "c"]), "`a`, `b` and `c`");
        assert_eq!(list(&["a", "b", "c", "d"]), "`a`, `b` and 2 more");
    }
}
