//! A part without its hexagonal recesses, for the checks recorded before hexagonal pockets were
//! located by their centre and the through ones called out (#661).

use draftwright::model::Analysis;

/// *a* without its hexagonal recesses; it must have one.
pub fn without_hexagons(mut a: Analysis) -> Analysis {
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
