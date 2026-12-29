//! Features from Rust quiddity (`bridge::native`: holes and hole patterns, fillets, chamfers,
//! countersinks, bosses, turned steps, grooves, flats, the steps, blends, slots and slot patterns,
//! polygonal bosses and stock, double-D bores, plates, gusset ribs and their patterns, oriented
//! slots and their patterns, raised pads): what the reader takes from quiddity's recognition
//! document, and what it refuses, on fixture and corpus parts.

#[path = "common/corpus.rs"]
mod corpus;
#[path = "common/facts.rs"]
mod facts;

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use draftwright::bridge::{Feature, native};
use draftwright::haecceity::Part;
use draftwright::model;
use serde_json::{Map, Value};

fn fixture(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(path)
}

fn gunzip(path: &Path) -> Option<String> {
    let mut text = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(path).ok()?)
        .read_to_string(&mut text)
        .unwrap();
    Some(text)
}

/// The STEP file of fixture *name*: `<name>.step`, or `<name>.step.gz` unpacked once into the
/// test's scratch directory.
fn plain_step(name: &str) -> PathBuf {
    let plain = fixture(&format!("{name}.step"));
    if plain.exists() {
        return plain;
    }
    let file = Path::new(name).file_name().unwrap().to_string_lossy();
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("native_{file}.step"));
    if !out.exists() {
        let mut bytes = Vec::new();
        flate2::read::GzDecoder::new(
            std::fs::File::open(fixture(&format!("{name}.step.gz"))).unwrap(),
        )
        .read_to_end(&mut bytes)
        .unwrap();
        // Written whole then renamed, so another test binary never reads half a file.
        let partial = out.with_extension(format!("step.{}", std::process::id()));
        std::fs::write(&partial, bytes).unwrap();
        std::fs::rename(&partial, &out).unwrap();
    }
    out
}

/// The native document of *name* (a fixture part), and the part.
fn document(name: &str) -> (Part, quiddity::recognition::RecognitionDocument) {
    document_at(&format!("parts/{name}.step"))
}

/// The native document of the fixture part at *path*, and the part.
fn document_at(path: &str) -> (Part, quiddity::recognition::RecognitionDocument) {
    let (part, _) = model::analyse(&fixture(path)).unwrap();
    let r = quiddity::correspondence::recognise(&part);
    let doc = quiddity::recognition::document(&r, part.faces.len());
    (part, doc)
}

#[test]
fn plate_holes_and_grid_are_read_in_the_parts_frame() {
    let (part, doc) = document("plate");
    let n = native::read(&part, &doc).unwrap();
    let ids: Vec<_> = n.holes.iter().map(|f| f.id.as_str()).collect();
    assert_eq!(ids, ["f:hole:f6", "f:hole:f7", "f:hole:f8", "f:hole:f9"]);
    for (f, face) in n.holes.iter().zip(6..) {
        assert_eq!((f.kind.as_str(), &f.faces), ("hole", &vec![face]));
        assert_eq!(f.geometry.axis, Some([0.0, 0.0, 1.0]));
        let p = f.geometry.pattern.as_ref().unwrap();
        assert_eq!((p.count, p.pitch), (4, 20.0));
    }
    assert_eq!(n.patterns.len(), 1);
    assert_eq!(n.patterns[0].id, "f:hole_pattern:f6");
    assert_eq!(n.patterns[0].arrangement, "grid");
    assert_eq!(n.patterns[0].faces, [6, 7, 8, 9]);
    assert!(
        n.recogniser.starts_with("quiddity-rust "),
        "{}",
        n.recogniser
    );
    assert_eq!(native::recognise(&part).unwrap(), n);
}

/// quiddity's discovery refusals (`slot_refusals`, quiddity#700, and the rest) are known but not
/// read: the document is still read, and each is counted as unrecognised. The families and their
/// record types are quiddity's own list (quiddity#733), so one it adds fails here.
#[test]
fn discovery_refusals_are_counted_not_refused() {
    let published: Vec<_> = quiddity::recognition::DISCOVERY_REFUSAL_TYPES
        .iter()
        .filter(|(f, _)| *f != "unmeasured_face_refusals")
        .copied()
        .collect();
    assert_eq!(native::DISCOVERY_REFUSALS, published);
    let (part, doc) = document("plate");
    let (_, plain) = model::analyse(&fixture("parts/plate.step")).unwrap();
    for (family, types) in native::DISCOVERY_REFUSALS {
        let mut doc = doc.clone();
        let mut r = doc.records[0].clone();
        r.id = format!("{family}/0");
        r.family = family.to_string();
        r.record_type = types[0].into();
        r.faces = vec![6, 7];
        r.parameters = serde_json::json!({"reason": "unproved source roles", "faces": [6, 7]})
            .as_object()
            .unwrap()
            .clone();
        doc.records.push(r);
        let n = native::read(&part, &doc).unwrap_or_else(|e| panic!("{family}: {e}"));
        assert_eq!(n.holes.len(), 4, "{family}");
        let mut analysis = plain.clone();
        model::recognise_document(&part, &mut analysis, &doc).unwrap();
        let u = analysis
            .unrecognised
            .iter()
            .find(|u| u.family == *family)
            .unwrap_or_else(|| panic!("{family} not counted"));
        assert_eq!(u.records, Some(1), "{family}");
    }
}

#[test]
fn the_reader_refuses_what_it_does_not_know() {
    let (part, doc) = document("plate");
    let refused = |edit: &dyn Fn(&mut quiddity::recognition::RecognitionDocument)| {
        let mut d = doc.clone();
        edit(&mut d);
        native::read(&part, &d).unwrap_err()
    };
    let e = refused(&|d| d.complete = Some(false));
    assert!(e.contains("recognition is incomplete"), "{e}");
    let e = refused(&|d| {
        d.failures.push(quiddity::features::FamilyFailure::panicked(
            "holes".into(),
            "recognition".into(),
            "injected failure".into(),
        ));
    });
    assert!(e.contains("holes") && e.contains("injected failure"), "{e}");
    let e = refused(&|d| d.schema_version = "quiddity-rust/recognition/1".into());
    assert!(e.contains("\"quiddity-rust/recognition/1\", not"), "{e}");
    // A record measured from its own origin is not in the file's coordinates.
    let e = refused(&|d| {
        d.records[0]
            .parameters
            .insert("origin".into(), serde_json::json!([1.0, 2.0, 3.0]));
    });
    assert!(e.contains("gives origin in the part's own frame"), "{e}");
    let e = refused(&|d| d.coordinate_space = "working".into());
    assert!(e.contains("\"working\" coordinates"), "{e}");
    let e = refused(&|d| d.face_count += 1);
    assert!(e.contains("11 faces and the part 10"), "{e}");
    let e = refused(&|d| d.records[0].family = "warp_drives".into());
    assert!(
        e.contains("family \"warp_drives\" this reader does not know"),
        "{e}"
    );
    let e = refused(&|d| d.records[0].record_type = "WarpDrive".into());
    assert!(e.contains("WarpDrive (holes), a record type"), "{e}");
    // A record type known to another family is not known to this one.
    let e = refused(&|d| d.records[0].record_type = "BoltCircle".into());
    assert!(e.contains("BoltCircle (holes)"), "{e}");
    let e = refused(&|d| d.records[0].faces = vec![10]);
    assert!(e.contains("names face 10"), "{e}");
    let e = refused(&|d| {
        let last = d.records.len() - 1;
        d.records[last].parameters.remove("holes");
    });
    assert!(e.contains("has no member holes"), "{e}");
}

#[test]
fn turned_part_families_are_read_with_draftwrights_ids() {
    let (part, doc) = document("turned");
    let n = native::read(&part, &doc).unwrap();
    let got: Vec<(&str, &str, &[usize])> = n
        .features
        .iter()
        .map(|f| (f.id.as_str(), f.kind.as_str(), f.faces.as_slice()))
        .collect();
    assert_eq!(
        got,
        [
            ("f:fillet:f1", "fillet", &[1][..]),
            ("f:fillet:f2", "fillet", &[2]),
            ("f:fillet:f5", "fillet", &[5]),
            ("f:fillet:f7", "fillet", &[7]),
            // v0.2.3: whole-body classification co-owns all faces; step records remain.
            (
                "f:turned_body:f0",
                "turned_body",
                &[0, 1, 2, 3, 4, 5, 6, 7, 8]
            ),
            ("f:turned_step:f0", "turned_step", &[0]),
            ("f:turned_step:f6", "turned_step", &[6]),
        ]
    );
    for f in &n.features {
        // An axis letter and a vector both read as the part's z axis.
        assert_eq!(f.geometry.axis, Some([0.0, 0.0, 1.0]), "{}", f.id);
        assert_eq!(f.geometry.pattern, None);
    }
    let step = n
        .features
        .iter()
        .find(|f| f.id == "f:turned_step:f6")
        .unwrap();
    assert_eq!(
        (
            step.parameters["lo"].as_f64(),
            step.parameters["hi"].as_f64()
        ),
        (Some(40.0), Some(70.0))
    );
    assert_eq!(
        step.geometry.sizes,
        BTreeMap::from([("diameter".into(), 16.0)])
    );
}

#[test]
fn the_reader_refuses_a_record_without_what_draftwright_reads() {
    let (part, doc) = document("turned");
    let fillet = doc
        .records
        .iter()
        .position(|r| r.family == "fillets")
        .unwrap();
    let refused = |edit: &dyn Fn(&mut quiddity::recognition::RecognitionDocument)| {
        let mut d = doc.clone();
        edit(&mut d);
        native::read(&part, &d).unwrap_err()
    };
    let e = refused(&|d| {
        d.records[fillet].parameters.remove("radius");
    });
    assert!(
        e.contains("(Fillet) has no radius, which draftwright reads; the fillets are not read"),
        "{e}"
    );
    let e = refused(&|d| {
        d.records[fillet]
            .parameters
            .insert("at".into(), "here".into());
    });
    assert!(e.contains("(Fillet)'s at is \"here\", not Point"), "{e}");
    let e = refused(&|d| {
        d.records[fillet]
            .parameters
            .insert("axis".into(), "w".into());
    });
    assert!(e.contains("'s axis is \"w\", not Axis"), "{e}");
    // Two fillets on the same faces are not refused (#589): they are left out and counted.
    let mut d = doc.clone();
    let faces = d.records[fillet + 1].faces.clone();
    d.records[fillet].faces = faces.clone();
    let n = native::read(&part, &d).unwrap();
    assert!(
        !n.features
            .iter()
            .any(|f| f.kind == "fillet" && f.faces == faces)
    );
    let families: Vec<&str> = n.unread.iter().map(|u| u.0.as_str()).collect();
    assert_eq!(families, ["fillets", "fillets"]);
    assert!(n.unread.iter().all(|u| u.1 == faces));
    let e = refused(&|d| d.records[fillet].faces.clear());
    assert!(e.contains("has no ascending faces"), "{e}");
}

/// Nested and shaped fields are checked as the readers use them: a turned profile's axis, origin
/// and body key (when there is a profile), a blend's path, an axis that must be a letter, a
/// record of a family read here as that family's; a field nothing reads is not required; a
/// record's faces must be strictly ascending.
#[test]
fn the_reader_checks_each_familys_fields() {
    let (part, doc) = document("turned");
    let of = |family: &str| doc.records.iter().position(|r| r.family == family).unwrap();
    let (fillet, step) = (of("fillets"), of("turned_steps"));
    let read = |edit: &dyn Fn(&mut quiddity::recognition::RecognitionDocument)| {
        let mut d = doc.clone();
        edit(&mut d);
        native::read(&part, &d)
    };
    let profile = |d: &mut quiddity::recognition::RecognitionDocument| match d.records[step]
        .parameters
        .get_mut("profile")
    {
        Some(Value::Object(p)) => p.clone(),
        p => panic!("{p:?}"),
    };
    let e = read(&|d| {
        let mut p = profile(d);
        p.remove("axis_origin");
        d.records[step]
            .parameters
            .insert("profile".into(), p.into());
    })
    .unwrap_err();
    assert!(
        e.contains("(TurnedStep) has no profile.axis_origin, which draftwright reads"),
        "{e}"
    );
    let e = read(&|d| {
        let mut p = profile(d);
        p.insert("body_key".into(), "b".into());
        d.records[step]
            .parameters
            .insert("profile".into(), p.into());
    })
    .unwrap_err();
    assert!(e.contains("'s profile.body_key is \"b\", not Key"), "{e}");
    // A direction where draftwright reads an axis letter is no file axis: the step is left out.
    let n = read(&|d| {
        let mut p = profile(d);
        p.insert("axis".into(), Value::from(vec![0.6, 0.8, 0.0]));
        d.records[step]
            .parameters
            .insert("profile".into(), p.into());
    })
    .unwrap();
    assert!(
        !n.features
            .iter()
            .any(|f| f.faces == doc.records[step].faces)
    );
    // No profile: nothing in it to check.
    read(&|d| {
        d.records[step]
            .parameters
            .insert("profile".into(), Value::Null);
    })
    .unwrap();
    // quiddity's reconciliation leaves this part no blend (each one is a fillet's), so a
    // fillet's record is made a blend's, with a circular path that lacks its radius.
    let e = read(&|d| {
        let r = &mut d.records[fillet];
        r.family = "blends".into();
        r.record_type = "Blend".into();
        let path = serde_json::json!({"center": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0]});
        r.parameters.insert("path".into(), path);
    })
    .unwrap_err();
    assert!(e.contains("(Blend)'s path is"), "{e}");
    assert!(e.contains("not BlendPath; the blends are not read"), "{e}");
    // A fillet's side is read nowhere, so it is not required.
    read(&|d| {
        d.records[fillet].parameters.remove("side");
    })
    .unwrap();
    // A record of a family read here is read as that family's: a fillet's record is no groove.
    let e = read(&|d| {
        d.records[fillet].family = "grooves".into();
        d.records[fillet].record_type = "Groove".into();
    })
    .unwrap_err();
    assert!(e.contains("(Groove) has no width"), "{e}");
    // A groove's axis must be a letter (lint/turned.rs reads it so): a direction is no file axis,
    // so the groove is left out.
    let n = read(&|d| {
        let r = &mut d.records[fillet];
        r.family = "grooves".into();
        r.record_type = "Groove".into();
        for (k, v) in [("width", 2.0), ("diameter", 9.0)] {
            r.parameters.insert(k.into(), v.into());
        }
        r.parameters.insert("profile".into(), Value::Null);
        r.parameters
            .insert("axis".into(), Value::from(vec![0.6, 0.8, 0.0]));
    })
    .unwrap();
    assert!(!n.features.iter().any(|f| f.kind == "groove"));
    // #233's families are checked as the others are: a fillet's record is no V channel.
    let e = read(&|d| {
        d.records[fillet].family = "v_channels".into();
        d.records[fillet].record_type = "VChannel".into();
    })
    .unwrap_err();
    assert!(e.contains("(VChannel)"), "{e}");
    assert!(e.contains("the v_channels are not read"), "{e}");
    // Faces must be strictly ascending: a face named twice is refused, for every family.
    let e = read(&|d| d.records[fillet].faces = vec![1, 1]).unwrap_err();
    assert!(e.contains("has no ascending faces"), "{e}");
    let (part, mut d) = document("plate");
    let h = d.records.iter().position(|r| r.family == "holes").unwrap();
    let f = d.records[h].faces[0];
    d.records[h].faces = vec![f, f];
    let e = native::read(&part, &d).unwrap_err();
    assert!(e.contains("has no ascending faces"), "{e}");
}

/// quiddity-rust's golden oriented slots: three `oriented_slot` features ranked by faces, and
/// their pattern checked but not made a feature (the bridge reads none of Python's); a pattern
/// whose member is no oriented slot, or one that names an oriented slot twice, or that lacks what
/// draftwright reads of its members, is refused.
#[test]
fn oriented_slots_are_read_and_their_pattern_checked() {
    let (part, doc) = document_at("recognition/golden/oriented_slots.step");
    let n = native::read(&part, &doc).unwrap();
    let ids: Vec<&str> = n
        .features
        .iter()
        .filter(|f| f.kind == "oriented_slot")
        .map(|f| f.id.as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "f:oriented_slot:f6",
            "f:oriented_slot:f10",
            "f:oriented_slot:f14"
        ]
    );
    assert!(n.features.iter().all(|f| f.kind != "oriented_slot_pattern"));
    for f in n.features.iter().filter(|f| f.kind == "oriented_slot") {
        assert!(f.geometry.sizes.contains_key("width"), "{}", f.id);
        assert!(f.geometry.sizes.contains_key("length"), "{}", f.id);
        assert_eq!(f.geometry.pattern, None, "{}", f.id);
    }
    let pattern = doc
        .records
        .iter()
        .position(|r| r.family == "slot_patterns")
        .unwrap();
    let refused = |edit: &dyn Fn(&mut quiddity::recognition::RecognitionDocument)| {
        let mut d = doc.clone();
        edit(&mut d);
        native::read(&part, &d).unwrap_err()
    };
    let members = |d: &mut quiddity::recognition::RecognitionDocument| -> Vec<Value> {
        d.records[pattern].parameters["slots"]
            .as_array()
            .unwrap()
            .clone()
    };
    let e = refused(&|d| {
        let mut m = members(d);
        m[1] = m[0].clone();
        d.records[pattern]
            .parameters
            .insert("slots".into(), m.into());
    });
    assert!(
        e.contains("one oriented slot in an oriented slot pattern twice"),
        "{e}"
    );
    let e = refused(&|d| {
        let mut m = members(d);
        m[0]["width"] = Value::from(99.0);
        d.records[pattern]
            .parameters
            .insert("slots".into(), m.into());
    });
    assert!(e.contains("matches 0 oriented slots, not one"), "{e}");
    let e = refused(&|d| {
        let mut m = members(d);
        m[0].as_object_mut().unwrap().remove("w_center");
        d.records[pattern]
            .parameters
            .insert("slots".into(), m.into());
    });
    assert!(
        e.contains("(OrientedSlot) has no center, which draftwright reads"),
        "{e}"
    );
    let slot = doc
        .records
        .iter()
        .position(|r| r.family == "slots")
        .unwrap();
    // quiddity 0.2.0 gives the slots as `slots` measured from an origin along their own axes
    // (#92); from 0.2.1, in the plate's file axes (#91), each claims all four walls and carries
    // a `source`. One without its depth extent still cannot be placed.
    assert!(!doc.records[slot].parameters["source"].is_null());
    let e = refused(&|d| {
        d.records[slot].parameters.remove("d_lo");
    });
    assert!(
        e.contains("(OrientedSlot) has no center, which draftwright reads"),
        "{e}"
    );
}

/// The reader's schema is the provider's: its version and every family and record type.
#[test]
fn the_reader_knows_the_providers_schema() {
    assert_eq!(
        native::SCHEMA_VERSION,
        quiddity::recognition::SCHEMA_VERSION
    );
    // quiddity 0.2.0 merged the oriented families into their plain ones (#92); the reader
    // restores them from the records' own fields (`native::in_file_axes`).
    let derived = [
        "oriented_chamfers",
        "oriented_slots",
        "oriented_slot_patterns",
    ];
    let read: Vec<_> = native::FAMILIES
        .iter()
        .filter(|(f, _)| !derived.contains(f))
        .copied()
        .collect();
    assert_eq!(read, quiddity::recognition::RECORD_TYPES);
}

/// quiddity and haecceity come from one commit of quiddity-rust: their `source` lines in
/// Cargo.lock agree.
#[test]
fn quiddity_and_haecceity_are_pinned_together() {
    let lock =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.lock")).unwrap();
    let field = |name: &str, key: &str| {
        let block = lock
            .split("[[package]]")
            .find(|b| b.contains(&format!("name = \"{name}\"\n")))
            .unwrap_or_else(|| panic!("{name} is not in Cargo.lock"));
        block
            .lines()
            .find_map(|l| l.strip_prefix(key))
            .unwrap()
            .to_string()
    };
    let pin = |name: &str| (field(name, "source = "), field(name, "version = "));
    // Either one git commit for both, or one crates.io release (published from one tag).
    let (source, _) = pin("haecceity");
    assert!(
        source.contains('#')
            || source == "\"registry+https://github.com/rust-lang/crates.io-index\"",
        "{source}"
    );
    assert_eq!(pin("quiddity"), pin("haecceity"));
}

/// Python quiddity 0.3.9 reports 12 countersinks on ctc04 (its recognition JSON, faces through
/// `caller_index`). They are the quarter-cone corner faces of the 5×45° pocket-rim chamfer, seated
/// only on the pockets' R5 corner walls, not countersinks (quiddity-rust #76): since 0.1.1 a
/// countersink's cone must run at least 270° round its axis. Native recognition reports none of
/// them, and no countersink at all on ctc04.
#[test]
fn ctc04_has_none_of_pythons_chamfer_corner_countersinks() {
    let Some(dir) = corpus::dir() else {
        eprintln!("SKIPPED: the corpus is not found; set DRAFTWRIGHT_CORPUS");
        return;
    };
    let json: Value =
        serde_json::from_str(&gunzip(&fixture("recognition/sheets/ctc04.json.gz")).unwrap())
            .unwrap();
    let python = json["quiddity"]["features"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["family"] == "countersinks")
        .count();
    assert_eq!(python, 12);
    let (part, _) = model::analyse(&dir.join(facts::load("ctc04").binding.file)).unwrap();
    let rs = native::recognise(&part).unwrap();
    let ours: Vec<&Vec<usize>> = rs
        .features
        .iter()
        .filter(|f| f.kind == "countersink")
        .map(|f| &f.faces)
        .collect();
    assert!(ours.is_empty(), "{ours:?}");
}

/// A slot pattern names its member slots by their IDs, in quiddity's order, and gives them and
/// itself their count and pitch, as the bridge does; a member that is not exactly one slot's
/// record, or a record without what draftwright reads of it, is refused.
#[test]
fn slot_patterns_name_their_member_slots() {
    let (part, doc) = document_at("recognition/slot_patterns/slot_array.step");
    let n = native::read(&part, &doc).unwrap();
    let slots: Vec<&Feature> = n.features.iter().filter(|f| f.kind == "slot").collect();
    let patterns: Vec<&Feature> = n
        .features
        .iter()
        .filter(|f| f.kind == "slot_pattern")
        .collect();
    assert_eq!((slots.len(), patterns.len()), (3, 1));
    let p = patterns[0];
    assert_eq!(p.id, "f:slot_pattern:f6");
    assert_eq!(p.geometry.subtype, "SlotArray");
    // quiddity 0.1.0 orders the members in the part's own frame, which runs the other way.
    assert_eq!(
        p.parameters["slots"],
        serde_json::json!(["f:slot:f14", "f:slot:f10", "f:slot:f6"])
    );
    for f in slots.iter().copied().chain([p]) {
        let pattern = f.geometry.pattern.as_ref().unwrap();
        assert_eq!((pattern.count, pattern.pitch), (3, 25.0), "{}", f.id);
    }
    let mut faces: Vec<usize> = slots.iter().flat_map(|f| f.faces.clone()).collect();
    faces.sort_unstable();
    assert_eq!(p.faces, faces);

    let of = |family: &str| doc.records.iter().position(|r| r.family == family).unwrap();
    let (slot, pattern) = (of("slots"), of("slot_patterns"));
    let refused = |edit: &dyn Fn(&mut quiddity::recognition::RecognitionDocument)| {
        let mut d = doc.clone();
        edit(&mut d);
        native::read(&part, &d).unwrap_err()
    };
    let e = refused(&|d| {
        d.records[slot].parameters.remove("w_center");
    });
    assert!(
        e.contains("(Slot) has no w_center, which draftwright reads; the slots are not read"),
        "{e}"
    );
    let member = |d: &mut quiddity::recognition::RecognitionDocument| match d.records[pattern]
        .parameters
        .get_mut("slots")
    {
        Some(Value::Array(a)) => a[0].as_object_mut().unwrap().clone(),
        s => panic!("{s:?}"),
    };
    // A member's record is checked as a slot's.
    let e = refused(&|d| {
        let mut m = member(d);
        m.remove("width");
        d.records[pattern].parameters["slots"][0] = m.into();
    });
    assert!(
        e.contains("(SlotArray)'s slots[0] (Slot) has no width, which draftwright reads"),
        "{e}"
    );
    // A member that is no slot's record, or two slots', is refused.
    let e = refused(&|d| {
        let mut m = member(d);
        m.insert("lo".into(), Value::from(-11.0));
        d.records[pattern].parameters["slots"][0] = m.into();
    });
    assert!(
        e.contains("f:slot_pattern:f6's member matches 0 slots"),
        "{e}"
    );
    let e = refused(&|d| {
        let m = member(d);
        d.records[pattern].parameters["slots"][1] = m.into();
    });
    assert!(e.contains("puts one slot in a slot pattern twice"), "{e}");
    let e = refused(&|d| {
        d.records[pattern].parameters["slots"] = Value::Array(Vec::new());
    });
    assert!(
        e.contains("(SlotArray)'s slots is [], not Records(\"Slot\")"),
        "{e}"
    );

    let (part, doc) = document_at("recognition/slot_patterns/slot_grid.step");
    let grid = doc
        .records
        .iter()
        .position(|r| r.record_type == "SlotGrid")
        .unwrap();
    let mut d = doc.clone();
    d.records[grid].parameters["rows"] = Value::from(3.0);
    let e = native::read(&part, &d).unwrap_err();
    assert!(e.contains("(SlotGrid)'s rows is 3.0, not Count"), "{e}");
    let n = native::read(&part, &doc).unwrap();
    let p = n
        .features
        .iter()
        .find(|f| f.kind == "slot_pattern")
        .unwrap();
    assert_eq!(p.parameters["slots"].as_array().map(Vec::len), Some(6));
}

/// The double-D bore, gusset rib, plate and polygonal stock records are checked against what
/// lint reads of them: a missing or mis-shaped field refuses the read, in a pattern's member ribs
/// too.
#[test]
fn bore_rib_plate_and_stock_fields_are_checked() {
    let refused = |path: &str, family: &str, edit: &dyn Fn(&mut Map<String, Value>)| {
        let (part, mut d) = document_at(path);
        let r = d
            .records
            .iter()
            .position(|r| r.family == family)
            .unwrap_or_else(|| panic!("{path} has no {family}"));
        native::read(&part, &d).unwrap();
        edit(&mut d.records[r].parameters);
        native::read(&part, &d).unwrap_err()
    };
    let e = refused(
        "recognition/golden/double_d_bore.step",
        "double_d_bores",
        &|p| {
            p.remove("through");
        },
    );
    assert!(e.contains("(DoubleDBore) has no through"), "{e}");
    let e = refused(
        "recognition/golden/polygonal_stock.step",
        "polygonal_stock",
        &|p| {
            p.insert("side_count".into(), Value::from(6.5));
        },
    );
    assert!(
        e.contains("(PolygonalStock)'s side_count is 6.5, not Count"),
        "{e}"
    );
    let e = refused("recognition/golden/gusset_ribs.step", "plates", &|p| {
        p.remove("u");
    });
    assert!(e.contains("(Plate) has no u"), "{e}");
    let e = refused("recognition/golden/gusset_ribs.step", "gusset_ribs", &|p| {
        p.insert("supports".into(), serde_json::json!([["y", 17.0]]));
    });
    assert!(
        e.contains("(GussetRib)'s supports is [[\"y\",17.0]], not Planes(2)"),
        "{e}"
    );
    let path = "recognition/golden/gusset_rib_patterns.step";
    let e = refused(path, "gusset_rib_patterns", &|p| {
        p.insert("mirror_plane".into(), serde_json::json!(["w", 0.0]));
    });
    assert!(e.contains("(GussetRibMirrorPair)'s mirror_plane is"), "{e}");
    let e = refused(path, "gusset_rib_patterns", &|p| {
        p["ribs"][1].as_object_mut().unwrap().remove("legs");
    });
    assert!(
        e.contains("(GussetRibMirrorPair)'s ribs[1] (GussetRib) has no legs"),
        "{e}"
    );
}

/// A raised pad's record is checked against what lint and dims read of it (its axis letter and
/// box): a missing or mis-shaped field refuses the read; its `direction`, which nothing reads, is
/// not required.
#[test]
fn pad_fields_are_checked() {
    let path = "recognition/steps/plates_pads_levels_and_slanted_steps.step";
    let (part, doc) = document_at(path);
    let r = doc.records.iter().position(|r| r.family == "pads").unwrap();
    let n = native::read(&part, &doc).unwrap();
    let pads: Vec<_> = n.features.iter().filter(|f| f.kind == "pad").collect();
    assert_eq!(pads.len(), 1);
    assert_eq!(pads[0].id, "f:pad:f16");
    assert_eq!(pads[0].faces, doc.records[r].faces);
    let edited = |edit: &dyn Fn(&mut Map<String, Value>)| {
        let mut d = doc.clone();
        edit(&mut d.records[r].parameters);
        native::read(&part, &d)
    };
    let e = edited(&|p| {
        p.remove("z1");
    })
    .unwrap_err();
    assert!(
        e.contains("(RaisedPad) has no z1, which draftwright reads"),
        "{e}"
    );
    // A direction where draftwright reads an axis letter is no file axis: the pad is left out.
    let n = edited(&|p| {
        p.insert("axis".into(), serde_json::json!([0.6, 0.8, 0.0]));
    })
    .unwrap();
    assert!(!n.features.iter().any(|f| f.kind == "pad"));
    let e = edited(&|p| {
        p.insert("axis".into(), serde_json::json!("w"));
    })
    .unwrap_err();
    assert!(e.contains("(RaisedPad)'s axis is \"w\", not Letter"), "{e}");
    let e = edited(&|p| {
        p.insert("x0".into(), Value::from("5.623"));
    })
    .unwrap_err();
    assert!(
        e.contains("(RaisedPad)'s x0 is \"5.623\", not Number"),
        "{e}"
    );
    edited(&|p| {
        p.remove("direction");
    })
    .unwrap();
}

/// The pad lint asks the same of a natively read pad as of the bridge's (Python quiddity 0.3.9's
/// record, in its working frame): the same parameters, and values within the 1e-3 quiddity rounds
/// a pad's box to (Python rounds it in its working frame, so the golden part's x location is
/// 90.000068 through the bridge and 90 natively), on the two fixture parts with pads.
#[test]
fn native_pads_lint_as_the_bridges_do() {
    let wanted = |a: &model::Analysis| -> Vec<(String, String, Vec<f64>)> {
        draftwright::lint::pads::wanted(a)
            .into_iter()
            .map(|w| (w.feature.id.clone(), w.parameter, w.values.unwrap()))
            .collect()
    };
    for (dir, name, pads) in [
        ("steps", "plates_pads_levels_and_slanted_steps", 1),
        ("issues", "whistle_frame_reference", 3),
    ] {
        let step = plain_step(&format!("recognition/{dir}/{name}"));
        let json = gunzip(&fixture(&format!("recognition/{dir}/{name}.json.gz"))).unwrap();
        let (part, mut native) = model::analyse(&step).unwrap();
        let mut bridged = native.clone();
        model::recognise_native(&part, &mut native).unwrap();
        model::recognise(&part, &mut bridged, &json).unwrap();
        assert!(
            native.unrecognised.iter().all(|u| u.family != "pads"),
            "{name}"
        );
        let (ours, theirs) = (wanted(&native), wanted(&bridged));
        assert_eq!(ours.len(), 5 * pads, "{name}: {ours:?}");
        assert_eq!(ours.len(), theirs.len(), "{name}: {ours:?} {theirs:?}");
        for (a, b) in ours.iter().zip(&theirs) {
            let near = a.2.len() == b.2.len()
                && a.2
                    .iter()
                    .zip(&b.2)
                    .all(|(x, y)| (x - y).abs() <= 1e-3 + 1e-9);
            assert!(a.0 == b.0 && a.1 == b.1 && near, "{name}: {a:?} {b:?}");
        }
    }
}

/// The corpus parts on which Rust quiddity finds raised pads (every corpus part read natively,
/// 2026-10-09: these four), each as Python quiddity 0.4.0.dev0's document gives it (its defining
/// faces' file indices, and its record mapped from the working frame into the file's): the same
/// faces, axis, sense and box. No compared recognition has these parts.
#[test]
fn corpus_pads_are_pythons() {
    let Some(dir) = corpus::dir() else {
        eprintln!("SKIPPED: the corpus is not found; set DRAFTWRIGHT_CORPUS");
        return;
    };
    type Pad = (&'static [usize], &'static str, i64, [f64; 6]);
    let cases: [(&str, &[Pad]); 4] = [
        (
            "mfcadpp_holdout/205.step",
            &[(
                &[1, 3, 7, 8, 9],
                "y",
                1,
                [43.259, 48.938, 24.485, 41.262, 7.769, 16.518],
            )],
        ),
        (
            "mfcadpp_holdout/238.step",
            &[(
                &[3, 5, 7, 8, 9],
                "z",
                -1,
                [21.588, 24.449, 0.0, 3.633, 0.0, 13.808],
            )],
        ),
        (
            "mfcadpp/10092.step",
            &[
                (
                    &[0, 3, 7, 9, 12],
                    "y",
                    1,
                    [0.0, 4.274, 10.285, 16.681, 36.317, 39.721],
                ),
                (
                    &[3, 14, 15, 16, 25],
                    "y",
                    1,
                    [0.0, 2.828, 12.327, 16.681, 0.0, 20.258],
                ),
            ],
        ),
        (
            "mfcadpp/10255.step",
            &[(
                &[0, 1, 2, 3, 20],
                "y",
                -1,
                [0.0, 3.592, 0.0, 4.785, 7.951, 12.438],
            )],
        ),
    ];
    for (file, expected) in cases {
        let (part, _) = model::analyse(&dir.join(file)).unwrap();
        let n = native::recognise(&part).unwrap();
        let pads: Vec<&Feature> = n.features.iter().filter(|f| f.kind == "pad").collect();
        assert_eq!(pads.len(), expected.len(), "{file}");
        for (f, (faces, axis, direction, b)) in pads.iter().zip(expected) {
            let p = &f.parameters;
            assert_eq!(f.faces, *faces, "{file}");
            assert_eq!(p["axis"], *axis, "{file} {}", f.id);
            assert_eq!(p["direction"].as_i64(), Some(*direction), "{file} {}", f.id);
            for (k, v) in ["x0", "x1", "y0", "y1", "z0", "z1"].iter().zip(b) {
                // Python rounds the box in its working frame, Rust in the file's.
                let got = p[*k].as_f64().unwrap();
                assert!(
                    (got - v).abs() <= 1e-3 + 1e-9,
                    "{file} {} {k}: {got} {v}",
                    f.id
                );
            }
        }
    }
}

/// A document of either schema reads the same; an unknown one is refused.
#[test]
fn recognition_6_and_7_read_the_same_and_8_is_refused() {
    let (part, mut doc) = document("turned");
    let mut read = |version: &str| {
        doc.schema_version = version.into();
        native::read(&part, &doc).map(|n| format!("{:?}", n.features))
    };
    let seven = read("quiddity-rust/recognition/7").unwrap();
    assert!(!seven.is_empty());
    assert_eq!(read("quiddity-rust/recognition/6").unwrap(), seven);
    let e = read("quiddity-rust/recognition/8").unwrap_err();
    assert!(e.contains("recognition/8"), "{e}");
}

/// Both minimum-version documents and the new measured-thread contract are read losslessly.
#[test]
fn modelled_threads_and_refusals_survive_recognition_and_analysis_json() {
    let (part, mut doc) = document("turned");
    assert_eq!(doc.schema_version, native::SCHEMA_VERSION);
    let parameters = serde_json::json!({
        "axis": {"point": [0, 0, 0], "direction": [0, 0, 1]},
        "side": "external", "major_diameter": 20, "minor_diameter": 19,
        "pitch": 1, "hand": "left", "starts": 2, "start": 2, "end": 10,
        "length": 8, "tolerances": {"diameter": 0.04, "pitch": 0.005, "axial": 0.01},
        "flank_faces": [0], "crest_faces": [1], "root_faces": [], "runout_faces": []
    });
    let mut thread = doc.records[0].clone();
    thread.id = "modelled_threads/0".into();
    thread.family = "modelled_threads".into();
    thread.record_type = "ModelledThread".into();
    thread.faces = vec![0, 1];
    thread.parameters = parameters.as_object().unwrap().clone();
    doc.records.push(thread);
    let mut refusal = doc.records.last().unwrap().clone();
    refusal.id = "modelled_thread_refusals/0".into();
    refusal.family = "modelled_thread_refusals".into();
    refusal.record_type = "ModelledThreadRefusal".into();
    refusal.parameters = serde_json::json!({
        "axis": {"point": [0, 0, 0], "direction": [0, 0, 1]},
        "faces": [0, 1], "reason": "inconsistent_pitch"
    })
    .as_object()
    .unwrap()
    .clone();
    doc.records.push(refusal);
    let json = serde_json::to_string(&doc).unwrap();
    let doc = serde_json::from_str(&json).unwrap();
    let mut analysis = model::analyse(&fixture("parts/turned.step")).unwrap().1;
    model::recognise_document(&part, &mut analysis, &doc).unwrap();
    let analysis: model::Analysis =
        serde_json::from_str(&serde_json::to_string(&analysis).unwrap()).unwrap();
    let thread = analysis
        .features
        .iter()
        .find(|f| f.kind == "modelled_thread")
        .unwrap();
    assert_eq!(thread.parameters, parameters.as_object().unwrap().clone());
    assert_eq!(thread.faces, [0, 1]);
    assert_eq!(thread.geometry.axis, Some([0.0, 0.0, 1.0]));
    for (name, size) in [
        ("major_diameter", 20.0),
        ("minor_diameter", 19.0),
        ("pitch", 1.0),
        ("starts", 2.0),
    ] {
        assert_eq!(thread.geometry.sizes[name], size);
    }
    assert!(
        analysis
            .unrecognised
            .iter()
            .all(|u| !u.family.starts_with("modelled_thread"))
    );
    assert!(
        analysis
            .recognition
            .as_ref()
            .unwrap()
            .refusals
            .iter()
            .any(|r| r.subtype == "ModelledThreadRefusal"
                && r.parameters["reason"] == "inconsistent_pitch")
    );
    let plan = model::plan_recovered(&analysis, &model::Spec::default()).unwrap();
    // The occurrence now has ISO 6410 depiction and a dimensional owner.
    assert!(
        !plan
            .problems
            .iter()
            .any(|p| p.code == "modelled_thread_not_depicted" && p.subjects.contains(&thread.id))
    );
    assert!(
        plan.dimensions
            .iter()
            .any(|d| d.id == format!("d:{}/thread", thread.id) && d.label.contains("M20×Ph2P1-LH"))
    );
    let reply = draftwright::api::call("plan", &serde_json::json!({"analysis": analysis})).unwrap();
    assert_eq!(reply, serde_json::to_value(&plan).unwrap());
    assert!(
        !plan
            .feature_dispositions
            .iter()
            .any(|d| d.subject == thread.id)
    );

    let mut bad = doc.clone();
    bad.schema_version = "quiddity-rust/recognition/5".into();
    assert!(
        native::read(&part, &bad)
            .unwrap_err()
            .contains("recognition/5\", not")
    );
    let index = doc
        .records
        .iter()
        .position(|r| r.family == "modelled_threads")
        .unwrap();
    for field in [
        "axis",
        "side",
        "major_diameter",
        "minor_diameter",
        "pitch",
        "hand",
        "starts",
        "start",
        "end",
        "length",
        "tolerances",
        "flank_faces",
        "crest_faces",
        "root_faces",
        "runout_faces",
    ] {
        let mut bad = doc.clone();
        bad.records[index].parameters.remove(field);
        assert!(
            native::read(&part, &bad).unwrap_err().contains(field),
            "{field}"
        );
    }
    let mut bad = doc.clone();
    bad.records[index].parameters["root_faces"] = serde_json::json!([0]);
    assert!(
        native::read(&part, &bad)
            .unwrap_err()
            .contains("face claims")
    );
    // A thread quiddity measures from its own origin is left out, not misread.
    let mut bad = doc.clone();
    bad.records[index]
        .parameters
        .insert("origin".into(), serde_json::json!([1.0, 2.0, 3.0]));
    assert!(
        !native::read(&part, &bad)
            .unwrap()
            .features
            .iter()
            .any(|f| f.faces == doc.records[index].faces)
    );
    assert!(native::left_in_frame(&bad.records[index]));
}

/// A thread refusal's faces are no hole (#218): the hole on them, and its pattern, are left out,
/// the others stay, and the refusal is reported against those faces.
#[test]
fn no_hole_is_built_on_faces_a_thread_refusal_names() {
    let (part, mut doc) = document("plate");
    let mut refusal = doc.records[0].clone();
    refusal.id = "modelled_thread_refusals/0".into();
    refusal.family = "modelled_thread_refusals".into();
    refusal.record_type = "ModelledThreadRefusal".into();
    refusal.faces = vec![6];
    refusal.parameters = serde_json::json!({
        "axis": {"point": [0, 0, 0], "direction": [0, 0, 1]},
        "faces": [6], "reason": "inconsistent_diameters"
    })
    .as_object()
    .unwrap()
    .clone();
    doc.records.push(refusal);
    let n = native::read(&part, &doc).unwrap();
    let faces: Vec<_> = n.holes.iter().map(|f| f.faces.clone()).collect();
    assert_eq!(faces, [vec![7], vec![8], vec![9]]);
    assert!(n.patterns.is_empty());

    let mut analysis = model::analyse(&fixture("parts/plate.step")).unwrap().1;
    model::recognise_document(&part, &mut analysis, &doc).unwrap();
    assert!(
        analysis
            .features
            .iter()
            .all(|f| !f.faces.contains(&6) || f.kind != "hole")
    );
    let plan = model::plan_recovered(&analysis, &model::Spec::default()).unwrap();
    let refused: Vec<_> = plan
        .problems
        .iter()
        .filter(|p| p.code == "modelled_thread_refused")
        .collect();
    assert_eq!(refused.len(), 1);
    assert_eq!(refused[0].severity, "warning");
    assert!(
        refused[0]
            .refs
            .contains(&"recognition:refusal:0".to_string())
    );
    assert!(refused[0].message.contains("inconsistent diameters"));

    // Declaring the feature on those faces, as the warning asks, settles it.
    let face = "face:6";
    let spec: model::Spec = serde_json::from_value(serde_json::json!({
        "schema": model::Spec::default().schema,
        "feature_declarations": [{"id": "f:declared:thread", "kind": "hole", "faces": [face]}],
    }))
    .unwrap();
    let plan = model::plan_recovered(&analysis, &spec).unwrap();
    assert!(
        plan.problems
            .iter()
            .all(|p| p.code != "modelled_thread_refused")
    );
}

/// A hole at the major diameter of the metric size a part is named for is reported as a possible
/// thread, and its callout stays measured; an authored thread resolves it (#218).
#[test]
fn a_smooth_hole_at_a_named_metric_size_is_a_possible_thread() {
    let (part, doc) = document("plate");
    let mut analysis = model::analyse(&fixture("parts/plate.step")).unwrap().1;
    model::recognise_document(&part, &mut analysis, &doc).unwrap();
    let possible = |spec: serde_json::Value| -> Vec<String> {
        let spec: model::Spec = serde_json::from_value(spec).unwrap();
        let plan = model::plan_recovered(&analysis, &spec).unwrap();
        plan.problems
            .iter()
            .filter(|p| p.code == "possible_thread")
            .flat_map(|p| p.subjects.clone())
            .collect()
    };
    let schema = model::Spec::default().schema;
    let titled =
        |title: &str| serde_json::json!({"schema": schema, "sheet": {"title": {"title": title}}});
    assert_eq!(
        possible(titled("M6x20 mounting plate")),
        ["f:hole:f6", "f:hole:f7", "f:hole:f8", "f:hole:f9"]
    );
    // No named size, another size, or a word that only starts with M.
    for title in ["Mounting plate", "M5 plate", "Model 6 plate", "6 mm plate"] {
        assert!(possible(titled(title)).is_empty(), "{title}");
    }
    // Info only: a plain bore at that size is as likely, and the pattern owns the thread.
    let plan = model::plan_recovered(
        &analysis,
        &serde_json::from_value(titled("M6 plate")).unwrap(),
    )
    .unwrap();
    let p = plan
        .problems
        .iter()
        .find(|p| p.code == "possible_thread")
        .unwrap();
    assert_eq!(p.severity, "info");
    assert!(p.message.contains("features/f:hole_pattern:f6/thread"));
    let mut spec = titled("M6 plate");
    spec["features"] = serde_json::json!({"f:hole:f6": {"thread": {"designation": "M6"}}});
    assert_eq!(possible(spec), ["f:hole:f7", "f:hole:f8", "f:hole:f9"]);
}

/// recognition/6 (quiddity #92) gives a record whose frame is not the file's an `origin` and its
/// coordinates as distances from it along named measuring axes. A plate or turned step so
/// given, along file axes, reads exactly as the same record in absolute file coordinates.
#[test]
fn a_record_measured_from_its_origin_reads_as_in_file_coordinates() {
    let origin = [3.25, -5.5, 7.125];
    let mut converted = 0;
    for name in ["plate", "turned"] {
        let (part, doc) = document(name);
        let mut moved = doc.clone();
        for r in &mut moved.records {
            if !matches!(r.family.as_str(), "plates" | "turned_steps") {
                continue;
            }
            let p = &mut r.parameters;
            let Some(w) = ["x", "y", "z"].iter().position(|l| p["axis"] == *l) else {
                continue;
            };
            for k in ["lo", "hi"] {
                p[k] = serde_json::json!(p[k].as_f64().unwrap() - origin[w]);
            }
            if r.family == "plates" {
                // Across the axis, descending, to check `u`/`v` go back by file axis.
                let [a, b] = match w {
                    0 => [2, 1],
                    1 => [2, 0],
                    _ => [1, 0],
                };
                let (u, v) = (p["u"].as_f64().unwrap(), p["v"].as_f64().unwrap());
                p.insert("u".into(), serde_json::json!(v - origin[a]));
                p.insert("v".into(), serde_json::json!(u - origin[b]));
                let letters = [["x", "y", "z"][a], ["x", "y", "z"][b]];
                p.insert("section_axes".into(), serde_json::json!(letters));
            }
            p.insert("origin".into(), serde_json::json!(origin));
            assert!(!native::left_in_frame(r), "{}", r.id);
            converted += 1;
        }
        assert_eq!(
            native::read(&part, &moved).unwrap(),
            native::read(&part, &doc).unwrap(),
            "{name}"
        );
    }
    assert!(converted >= 2, "{converted}");
}

/// threaded_connector_109 is turned about file z in a frame turned about it, so quiddity 0.2.0
/// gives its turned steps from that frame's origin: all are read, and their turned profiles keyed
/// by their own boxes.
#[test]
fn threaded_connector_109s_framed_records_are_read_in_file_coordinates() {
    let Some(dir) = corpus::dir() else {
        eprintln!("SKIPPED: the corpus is not found; set DRAFTWRIGHT_CORPUS");
        return;
    };
    let (part, _) = model::analyse(&dir.join("cadgenbench/threaded_connector_109.step")).unwrap();
    let r = quiddity::correspondence::recognise(&part);
    let doc = quiddity::recognition::document(&r, part.faces.len());
    let framed: Vec<_> = doc
        .records
        .iter()
        .filter(|r| r.parameters.contains_key("origin"))
        .collect();
    assert!(
        framed.iter().any(|r| r.family == "turned_steps"),
        "{:?}",
        framed.iter().map(|r| &r.id).collect::<Vec<_>>()
    );
    assert!(framed.iter().all(|r| !native::left_in_frame(r)));
    let n = native::read(&part, &doc).unwrap();
    // quiddity 0.5.5 requires a flat to cut through the stock: face 139, a near-radial wall
    // through the axis, is no flat (its old "across 52.571" was never an across-flats size).
    assert!(doc.records.iter().all(|r| r.family != "flats"));
    assert!(n.features.iter().all(|f| f.kind != "flat"));
    let turned: Vec<_> = n
        .features
        .iter()
        .filter(|f| f.kind == "turned_step")
        .collect();
    assert_eq!(
        turned.len(),
        framed.iter().filter(|r| r.family == "turned_steps").count()
    );
    for f in turned {
        let p = &f.parameters;
        assert!(!p.contains_key("origin"), "{}", f.id);
        let (lo, hi) = (p["lo"].as_f64().unwrap(), p["hi"].as_f64().unwrap());
        assert!(
            (0.0..=420.0).contains(&lo) && lo < hi && hi <= 420.0,
            "{} {lo} {hi}",
            f.id
        );
        assert_eq!(
            p["profile"]["axis_origin"],
            serde_json::json!([0.0, 0.0, 0.0])
        );
    }
}

/// The (first) set of faces that carries more than one feature of *kind*, and those features.
fn sharing<'a>(features: &'a [Feature], kind: &str) -> Vec<&'a Feature> {
    let of_kind: Vec<&Feature> = features.iter().filter(|f| f.kind == kind).collect();
    of_kind
        .iter()
        .find(|f| of_kind.iter().filter(|g| g.faces == f.faces).count() > 1)
        .map(|f| {
            of_kind
                .iter()
                .copied()
                .filter(|g| g.faces == f.faces)
                .collect()
        })
        .unwrap_or_default()
}

/// A hub whose one outside face carries a turned step below a rim and another above it
/// (`hub_rim_steps.step`, built the way a handwheel is, #589). Before #589 the whole part was
/// refused ("quiddity reports two turned_steps on faces [..]; they cannot be told apart"). The
/// two are told apart by their extents along the axis: both are read, with IDs in that order,
/// and both are drawn.
#[test]
fn two_turned_steps_on_one_face_are_told_apart_by_their_extents() {
    let (part, doc) = document("hub_rim_steps");
    let n = native::read(&part, &doc).unwrap();
    assert!(n.unread.is_empty(), "{:?}", n.unread);
    let steps = sharing(&n.features, "turned_step");
    assert_eq!(steps.len(), 2, "{:?}", n.features);
    let lo = |f: &Feature| f.parameters["lo"].as_f64().unwrap();
    let hi = |f: &Feature| f.parameters["hi"].as_f64().unwrap();
    // Below the rim, then above it: the IDs follow the extents.
    assert!(hi(steps[0]) <= lo(steps[1]) + 1e-6, "{steps:?}");
    let anchor = steps[0].id.trim_end_matches("_0");
    assert_eq!(steps[0].id, format!("{anchor}_0"));
    assert_eq!(steps[1].id, format!("{anchor}_1"));
    for f in &steps {
        assert!(
            (f.parameters["diameter"].as_f64().unwrap() - 30.0).abs() < 1e-6,
            "{f:?}"
        );
    }
    // The same IDs from the same file, whatever order quiddity lists the records in.
    let mut reversed = doc.clone();
    reversed.records.reverse();
    let again = native::read(&part, &reversed).unwrap();
    let ids = |n: &native::Native| {
        let mut ids: Vec<_> = sharing(&n.features, "turned_step")
            .iter()
            .map(|f| (f.id.clone(), lo(f)))
            .collect();
        ids.sort_by(|a, b| a.0.cmp(&b.0));
        ids
    };
    assert_eq!(ids(&again), ids(&n));

    // The drawing states both: each step's diameter, and each step's length, given or covered.
    let (_, mut a) = model::analyse(&fixture("parts/hub_rim_steps.step")).unwrap();
    model::recognise_document(&part, &mut a, &doc).unwrap();
    let plan = model::plan(&a, &model::Spec::default()).unwrap();
    for f in &steps {
        for parameter in ["step.diameter", "step.length"] {
            let stated = plan.dimensions.iter().any(|d| {
                d.measurements
                    .iter()
                    .any(|m| m.feature == f.id && m.parameter == parameter)
            });
            let covered = plan
                .omitted
                .iter()
                .any(|o| o.id == format!("d:{}/{parameter}", f.id));
            assert!(stated || covered, "{} {parameter}", f.id);
        }
    }
    // Nothing of the steps is left out (the spokes' circular pattern is another matter).
    assert!(
        !plan
            .problems
            .iter()
            .any(|p| p.code == "features_not_recognised" && p.message.contains("turned step")),
        "{:?}",
        plan.problems
    );
}

/// Two turned steps on the same faces that their extents do not tell apart have no ID apart:
/// both are left out and counted as unrecognised, and the plan says so, rather than refusing
/// the part (#589).
#[test]
fn turned_steps_nothing_tells_apart_are_left_out_and_counted() {
    let (part, mut doc) = document("hub_rim_steps");
    let n = native::read(&part, &doc).unwrap();
    let faces = sharing(&n.features, "turned_step")[0].faces.clone();
    let twins: Vec<usize> = (0..doc.records.len())
        .filter(|&i| doc.records[i].family == "turned_steps" && doc.records[i].faces == faces)
        .collect();
    assert_eq!(twins.len(), 2);
    let first = doc.records[twins[0]].parameters.clone();
    for k in ["lo", "hi"] {
        doc.records[twins[1]]
            .parameters
            .insert(k.into(), first[k].clone());
    }
    let n = native::read(&part, &doc).unwrap();
    assert!(sharing(&n.features, "turned_step").is_empty());
    assert!(!n.features.iter().any(|f| f.faces == faces));
    let family =
        |n: &native::Native| -> Vec<String> { n.unread.iter().map(|u| u.0.clone()).collect() };
    assert_eq!(family(&n), ["turned_steps", "turned_steps"]);

    let (_, mut a) = model::analyse(&fixture("parts/hub_rim_steps.step")).unwrap();
    model::recognise_document(&part, &mut a, &doc).unwrap();
    let plan = model::plan(&a, &model::Spec::default()).unwrap();
    let p = plan
        .problems
        .iter()
        .find(|p| p.code == "features_not_recognised")
        .expect("the left-out steps are reported");
    assert!(p.message.contains("2 turned steps"), "{}", p.message);
    // Which: the Analysis keeps the left-out group's faces, and the warning names them (#593).
    let u = a
        .unrecognised
        .iter()
        .find(|u| u.family == "turned_steps")
        .unwrap();
    assert_eq!(u.left_out, std::slice::from_ref(&faces));
    let named: Vec<String> = faces.iter().map(|f| format!("face:{f}")).collect();
    assert!(
        p.message
            .contains(&format!("turned steps on {}", named.join(", "))),
        "{}",
        p.message
    );
}

/// Two holes on the same faces have no ID apart: both are left out, with the pattern they belong
/// to, and counted as unrecognised, rather than refusing the part (#589).
#[test]
fn holes_on_the_same_faces_are_left_out_with_their_pattern_and_counted() {
    let (part, mut doc) = document("plate");
    let n = native::read(&part, &doc).unwrap();
    assert_eq!((n.holes.len(), n.patterns.len()), (4, 1));
    let holes: Vec<usize> = (0..doc.records.len())
        .filter(|&i| doc.records[i].family == "holes")
        .collect();
    let faces = doc.records[holes[1]].faces.clone();
    doc.records[holes[0]].faces = faces.clone();
    let n = native::read(&part, &doc).unwrap();
    assert_eq!(n.holes.len(), 2, "{:?}", n.holes);
    assert!(!n.holes.iter().any(|f| f.faces == faces));
    assert!(n.patterns.is_empty(), "{:?}", n.patterns);
    let families: Vec<&str> = n.unread.iter().map(|u| u.0.as_str()).collect();
    assert_eq!(families, ["holes", "holes", "hole_patterns"]);
    assert_eq!(n.unread[0].1, faces);

    let (_, mut a) = model::analyse(&fixture("parts/plate.step")).unwrap();
    model::recognise_document(&part, &mut a, &doc).unwrap();
    let plan = model::plan(&a, &model::Spec::default()).unwrap();
    let p = plan
        .problems
        .iter()
        .find(|p| p.code == "features_not_recognised")
        .expect("the left-out holes are reported");
    assert!(
        p.message.contains("2 holes") && p.message.contains("1 hole pattern"),
        "{}",
        p.message
    );
    // Which: the two holes' faces, and the pattern's (its members' faces), are named (#593).
    let holes = a.unrecognised.iter().find(|u| u.family == "holes").unwrap();
    assert_eq!(holes.left_out, std::slice::from_ref(&faces));
    let pattern = a
        .unrecognised
        .iter()
        .find(|u| u.family == "hole_patterns")
        .unwrap();
    assert_eq!(pattern.left_out.len(), 1);
    let named = |faces: &[usize]| {
        faces
            .iter()
            .map(|f| format!("face:{f}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    assert!(
        p.message.contains(&format!("holes on {}", named(&faces)))
            && p.message
                .contains(&format!("hole patterns on {}", named(&pattern.left_out[0]))),
        "{}",
        p.message
    );
}

/// Two plates with blind holes open at one place on the face they share each keep their own grid
/// of their own holes: the holes are told apart by their bores' faces (#643).
#[test]
fn mating_plates_keep_their_own_hole_grids() {
    for (name, upper) in [("six", 6), ("eight", 8)] {
        let (part, doc) = document_at(&format!("parts/mating-plates-{name}.step.gz"));
        let n = native::read(&part, &doc).unwrap();
        assert!(n.unread.is_empty(), "{name}: {:?}", n.unread);
        let holes: BTreeMap<&str, &Feature> = n.holes.iter().map(|f| (f.id.as_str(), f)).collect();
        assert_eq!(holes.len(), 6 + upper, "{name}");
        let mut grids = Vec::new();
        for p in &n.patterns {
            assert_eq!(p.arrangement, "grid", "{name}");
            // The way a hole opens tells its plate: up from the lower, down from the upper.
            let ways: Vec<bool> = p
                .members
                .iter()
                .map(|m| holes[m.as_str()].geometry.position[2] > 12.0)
                .collect();
            assert!(ways.iter().all(|w| *w == ways[0]), "{name}: {ways:?}");
            assert!(p.members.iter().all(|m| {
                let hole = holes[m.as_str()].geometry.pattern.as_ref();
                hole.unwrap().count == p.members.len()
            }));
            grids.push((ways[0], p.members.len()));
        }
        grids.sort_unstable();
        assert_eq!(grids, [(false, 6), (true, upper)], "{name}");
    }
}

/// Two hole patterns of the same holes have the same faces, so no ID apart: both are left out
/// and counted, and their holes are read singly (#589).
#[test]
fn hole_patterns_of_the_same_holes_are_left_out_and_counted() {
    let (part, mut doc) = document("plate");
    let pattern = doc
        .records
        .iter()
        .find(|r| r.family == "hole_patterns")
        .unwrap()
        .clone();
    doc.records.push(pattern);
    let n = native::read(&part, &doc).unwrap();
    assert_eq!(n.holes.len(), 4);
    assert!(n.patterns.is_empty(), "{:?}", n.patterns);
    let families: Vec<&str> = n.unread.iter().map(|u| u.0.as_str()).collect();
    assert_eq!(families, ["hole_patterns", "hole_patterns"]);
    // Both name the same faces, their members', and the Analysis keeps them as one group.
    assert_eq!(n.unread[0].1, n.unread[1].1);
    let (_, mut a) = model::analyse(&fixture("parts/plate.step")).unwrap();
    model::recognise_document(&part, &mut a, &doc).unwrap();
    let u = a
        .unrecognised
        .iter()
        .find(|u| u.family == "hole_patterns")
        .unwrap();
    assert_eq!(u.records, Some(2));
    assert_eq!(u.left_out.len(), 1, "{:?}", u.left_out);
    let plan = model::plan(&a, &model::Spec::default()).unwrap();
    let p = plan
        .problems
        .iter()
        .find(|p| p.code == "features_not_recognised")
        .expect("the left-out patterns are reported");
    let named: Vec<String> = u.left_out[0].iter().map(|f| format!("face:{f}")).collect();
    assert!(
        p.message
            .contains(&format!("hole patterns on {}", named.join(", "))),
        "{}",
        p.message
    );
}

/// *doc* with quiddity's refusals and pockets replaced by one pocket on *walls*, refused as a
/// section recess with the further faces *others*.
fn refused_pocket(
    doc: &quiddity::recognition::RecognitionDocument,
    walls: [usize; 2],
    others: &[usize],
) -> quiddity::recognition::RecognitionDocument {
    let mut doc = doc.clone();
    let pocket = doc
        .records
        .iter()
        .find(|r| r.family == "pockets")
        .unwrap()
        .clone();
    let refusal = doc
        .records
        .iter()
        .find(|r| r.record_type == "SectionRecessRefusal")
        .unwrap()
        .clone();
    doc.records
        .retain(|r| r.family != "pockets" && r.family != "section_recesses");
    let mut all: Vec<usize> = walls.iter().chain(others).copied().collect();
    all.sort_unstable();
    for mut r in [pocket, refusal] {
        r.faces = walls.to_vec();
        if r.family == "section_recesses" {
            r.parameters.insert(
                "evidence".into(),
                serde_json::json!({ "defining_faces": walls, "constituent_faces": all }),
            );
        }
        doc.records.push(r);
    }
    doc
}

/// The slits of a tube's end are refused as section recesses, as their ends are cylinders. Their
/// own faces prove them: each pair in line is one through notch, with its width, depth and
/// position on the drawing, and nothing is stated twice.
#[test]
fn slits_quiddity_refuses_as_recesses_are_dimensioned() {
    let (part, doc) = document("slit_tube");
    let refused = |doc: &quiddity::recognition::RecognitionDocument| {
        doc.records
            .iter()
            .filter(|r| r.record_type == "SectionRecessRefusal")
            .count()
    };
    assert_eq!(refused(&doc), 4);
    let (_, mut a) = model::analyse(&fixture("parts/slit_tube.step")).unwrap();
    model::recognise_document(&part, &mut a, &doc).unwrap();
    assert!(a.recognition.as_ref().unwrap().refusals.is_empty());
    let slits: Vec<_> = a
        .features
        .iter()
        .filter(|f| f.kind == "rectangular_through_notch")
        .collect();
    assert_eq!(slits.len(), 2, "{slits:?}");
    let plan = model::plan(&a, &model::Spec::default()).unwrap();
    for f in slits {
        assert_eq!(f.faces.len(), 4, "{f:?}");
        for (parameter, value) in [("notch_width.length", 2.0), ("notch_depth.length", 8.0)] {
            let stated = plan.dimensions.iter().any(|d| {
                d.measurements.iter().any(|m| {
                    m.feature == f.id && m.parameter == parameter && (m.value - value).abs() < 1e-6
                })
            });
            assert!(stated, "{} {parameter}", f.id);
        }
    }
    // The height of the slits' floor is the overall height less their depth, so it is not stated.
    assert!(
        !plan
            .dimensions
            .iter()
            .any(|d| d.id.starts_with("d:step_level/")),
        "{:?}",
        plan.dimensions
    );
}

/// A pocket record is not drawn on its word: unless its two walls face each other over the one
/// floor they stand on, the refusal stays, and nothing is dimensioned from the record.
#[test]
fn a_refused_pocket_its_faces_do_not_prove_stays_refused() {
    let (part, doc) = document("slit_tube");
    let evidence = |r: &quiddity::recognition::Record| -> ([usize; 2], usize) {
        let faces = |k: &str| -> Vec<usize> {
            r.parameters["evidence"][k]
                .as_array()
                .unwrap()
                .iter()
                .map(|f| f.as_u64().unwrap() as usize)
                .collect()
        };
        let walls: [usize; 2] = faces("defining_faces").try_into().unwrap();
        let floor = faces("constituent_faces")
            .into_iter()
            .find(|f| !walls.contains(f))
            .unwrap();
        (walls, floor)
    };
    let slits: Vec<_> = doc
        .records
        .iter()
        .filter(|r| r.record_type == "SectionRecessRefusal")
        .map(evidence)
        .collect();
    let (walls, floor) = slits[0];
    let (other, far) = slits[1];
    let notches = |doc: &quiddity::recognition::RecognitionDocument| {
        let (_, mut a) = model::analyse(&fixture("parts/slit_tube.step")).unwrap();
        model::recognise_document(&part, &mut a, doc).unwrap();
        (
            a.features
                .iter()
                .filter(|f| f.kind == "rectangular_through_notch")
                .count(),
            a.recognition.unwrap().refusals.len(),
        )
    };
    // The slit itself is read from the same edited document.
    assert_eq!(notches(&refused_pocket(&doc, walls, &[floor])), (1, 0));
    // A further face shapes it, its floor is another slit's, or its walls are of two slits.
    assert_eq!(notches(&refused_pocket(&doc, walls, &[floor, far])), (0, 1));
    assert_eq!(notches(&refused_pocket(&doc, walls, &[far])), (0, 1));
    assert_eq!(
        notches(&refused_pocket(&doc, [walls[0], other[0]], &[floor])),
        (0, 1)
    );
}

/// quiddity takes some raised pads for pockets: their walls face outwards, so they are no gap.
#[test]
fn a_raised_pad_taken_for_a_pocket_stays_refused() {
    let (_, slit) = document("slit_tube");
    let (part, doc) = document("plate");
    let (_, mut a) = model::analyse(&fixture("parts/plate.step")).unwrap();
    // The plate's own two long sides, standing under its top.
    let side = |k: usize, sign: f64| {
        a.face_attachments
            .iter()
            .position(|f| f.normal.is_some_and(|n| n[k] * sign > 0.999))
            .unwrap()
    };
    let (low, high, top) = (side(1, -1.0), side(1, 1.0), side(2, 1.0));
    let mut walls = [low, high];
    walls.sort_unstable();
    let mut faked = doc.clone();
    faked.records.extend(
        refused_pocket(&slit, walls, &[top])
            .records
            .into_iter()
            .filter(|r| r.family == "pockets" || r.family == "section_recesses"),
    );
    model::recognise_document(&part, &mut a, &faked).unwrap();
    assert!(
        a.features
            .iter()
            .all(|f| f.kind != "rectangular_through_notch")
    );
    assert_eq!(a.recognition.unwrap().refusals.len(), 1);
}
