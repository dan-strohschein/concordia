//! Create Editable Copy (M20 20.3): `anim.clip_copy` samples an imported clip into a text clip
//! that plays the same within 1e-6, keeps its notifies and tracks, and is one undo step.

use serde_json::{Value, json};

use super::anim_project::{MODEL, RAISE, Stage, WALK, pointer};

const ACTOR: &str = "agent:test";
const COPY: &str = "assets/anim/clips/walk_copy.clip.ron";

fn copy(s: &mut Stage) -> Value {
    s.ok(
        "anim.clip_copy",
        json!({"clip": WALK, "path": COPY, "actor": ACTOR}),
    )
}

fn samples(s: &mut Stage, clip: &str, to: u64) -> Value {
    s.ok(
        "anim.clip_get",
        json!({"clip": clip, "samples": true, "from": 0, "to": to}),
    )["samples"]
        .clone()
}

/// The largest difference between two lists of per-frame vectors.
fn widest(a: &Value, b: &Value) -> f64 {
    let flat = |v: &Value| -> Vec<f64> {
        v.as_array()
            .unwrap()
            .iter()
            .flat_map(|s| s.as_array().unwrap().iter().map(|x| x.as_f64().unwrap()))
            .collect()
    };
    let (a, b) = (flat(a), flat(b));
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(&b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f64::max)
}

#[test]
fn a_copy_samples_within_1e6_of_the_imported_clip() {
    let mut s = Stage::new();
    let out = copy(&mut s);
    assert_eq!(out["path"], COPY);
    let frames = out["frames"].as_u64().unwrap();
    assert!(out["bones"].as_u64().unwrap() >= 5, "{out}");
    let copied = samples(&mut s, COPY, frames);
    let original = samples(&mut s, WALK, frames);
    let mut compared = 0;
    for row in copied.as_array().unwrap() {
        let bone = &row["bone"];
        let source = original
            .as_array()
            .unwrap()
            .iter()
            .find(|r| &r["bone"] == bone)
            .unwrap_or_else(|| panic!("{bone} isn't in the original"));
        for part in ["translation", "rotation", "scale"] {
            if row[part].is_null() {
                continue;
            }
            let d = widest(&row[part], &source[part]);
            assert!(d <= 1e-6, "{bone} {part} differs by {d}");
            compared += 1;
        }
    }
    assert!(compared >= 5, "{compared} parts compared");
}

#[test]
fn a_copy_keeps_notifies_tracks_and_names_its_source() {
    let mut s = Stage::new();
    s.ok(
        "anim.clip_apply",
        json!({"clip": WALK, "actor": ACTOR, "edits": [
            {"AddTrack": {"name": "Feet"}},
            {"AddEvent": {"name": "footstep", "frame": 3, "track": "Feet"}},
            {"AddEvent": {"name": "breath", "frame": 6.4}},
        ]}),
    );
    copy(&mut s);
    let clip = s.ok("anim.clip_get", json!({"clip": COPY}));
    assert_eq!(clip["kind"], "text");
    assert_eq!(clip["read_only"], false);
    assert_eq!(clip["source"], WALK);
    assert_eq!(clip["preview_mesh"], MODEL);
    assert_eq!(clip["tracks"], json!(["1", "Feet"]));
    assert_eq!(
        clip["events"],
        json!([
            {"name": "footstep", "index": 0, "frame": 3.0, "track": "Feet"},
            {"name": "breath", "index": 0, "frame": 6.0, "track": "1"},
        ]),
        "events land on their nearest whole frame"
    );
    let edited = s.ok(
        "anim.clip_apply",
        json!({"clip": COPY, "actor": ACTOR, "edits": [{"SetHeader": {"looping": false}}]}),
    );
    assert_eq!(edited["written"], true, "the copy is editable");
}

#[test]
fn a_copy_is_one_undo_step() {
    let mut s = Stage::new();
    copy(&mut s);
    assert!(s.read(COPY).is_some());
    s.ok("txn.undo", json!({"actor": ACTOR}));
    assert!(s.read(COPY).is_none(), "undo removes the copy");
    s.ok("txn.redo", json!({"actor": ACTOR}));
    assert!(s.read(COPY).is_some());
}

#[test]
fn bad_copies_are_refused_with_pointers() {
    let mut s = Stage::new();
    copy(&mut s);
    let cases = [
        (json!({"clip": WALK, "path": COPY}), "/path"),
        (json!({"clip": RAISE, "path": "assets/x.clip.ron"}), "/clip"),
        (
            json!({"clip": WALK, "path": "assets/x.clip.ron", "rate": 0}),
            "/rate",
        ),
        (json!({"clip": WALK, "path": "assets/x.txt"}), "/path"),
        (
            json!({"clip": "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb#clip/nope", "path": "assets/x.clip.ron"}),
            "/clip",
        ),
    ];
    for (params, want) in cases {
        let mut params = params;
        params["actor"] = json!(ACTOR);
        let e = s.err("anim.clip_copy", params.clone());
        assert_eq!(pointer(&e), want, "{params}: {}", e.message);
    }
}

/// Undo keeps a written file's whole text before and after (ADR-0421's risk): the copy of the
/// largest fixture clip is measured, and must stay under 1 MiB a side.
#[test]
fn the_undo_cost_of_the_largest_fixture_copy_is_measured() {
    let mut s = Stage::new();
    let out = copy(&mut s);
    let bytes = s.read(COPY).unwrap().len();
    eprintln!(
        "undo cost: {bytes} bytes for {} bones x {} frames (one edit keeps it twice)",
        out["bones"], out["frames"]
    );
    assert!(bytes < 1 << 20, "{bytes} bytes");
}
