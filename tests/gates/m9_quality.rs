//! M9's quality gate (Photon against the path tracer, P11). Phase 9.0b6 adds what passes now: the
//! gate scenes load headless and their path-traced references are blessed with a tolerance each;
//! each later phase adds its assertions here when it makes them pass, so `main` is never red.

use std::path::Path;

use concordia_testkit::golden::Golden;
use concordia_tests::scene_build::SceneBuilder;
use serde_json::json;

/// The gate scenes (`examples/m9-photon`).
pub(crate) const SCENES: [&str; 5] = ["atrium", "dark_room", "door", "gallery", "fog_hall"];

/// Every scene's references: an eye-level (the scene camera) and a high corner view.
pub(crate) fn references() -> Vec<String> {
    SCENES
        .iter()
        .flat_map(|s| [format!("m9_{s}_eye"), format!("m9_{s}_iso")])
        .collect()
}

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))
}

fn golden() -> Golden {
    let dir = root().join("tests/golden");
    Golden::new(dir.clone(), dir.join("../review"), false, false)
}

#[test]
fn m9_scenes_load_headless() {
    let project = root().join("examples/m9-photon");
    let mut b = SceneBuilder::open(&project, "tool:m9-gate", "m9-gate").unwrap();
    for scene in SCENES {
        b.call(
            "scene.open",
            json!({"path": format!("scenes/{scene}.scene.ron"), "discard": true}),
        )
        .unwrap_or_else(|e| panic!("{scene}: {e}"));
        let info = b.call("scene.info", json!({})).unwrap();
        let entities = info["entity_count"].as_u64().unwrap_or(0);
        assert!(entities > 5, "{scene} has its room: {info}");
        let cameras = b
            .call("query.run", json!({"with": ["Camera"]}))
            .unwrap_or_else(|e| panic!("{scene}: {e}"));
        let found = cameras["rows"].as_array().map_or(0, Vec::len);
        assert_eq!(found, 1, "{scene} has its eye-level camera: {cameras}");
    }
}

#[test]
fn m9_references_are_blessed() {
    let store = golden();
    for name in references() {
        let file = store
            .reference(&name)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(
            file.blessed.is_some(),
            "{name} is blessed (`just bless-reference {name}`)"
        );
        let png = root().join(format!("tests/golden/m4_reference/{name}.png"));
        assert!(png.is_file(), "{name}.png");
    }
}

#[test]
fn every_m9_scene_has_a_tolerance_entry() {
    let text =
        std::fs::read_to_string(root().join("tests/golden/m4_reference/tolerances.ron")).unwrap();
    let tolerances: concordia_testkit::golden::Tolerances =
        concordia_scene::read_document(&text).unwrap();
    for name in references() {
        assert!(
            tolerances.goldens.contains_key(&name),
            "{name} has its own tolerance"
        );
    }
}

/// Probe GI's FLIP against each reference: gate item 1's denominators for `0.7 ×` (P11), on
/// whatever device runs it (`CONCORDIA_CAPS_MASK=ray_tracing` for the software path). Printed for
/// the plan's record; only a sanity bound is asserted here.
#[test]
fn m9_probe_gi_baselines() {
    use concordia_testkit::golden::flip_score;
    std::env::set_current_dir(root()).unwrap();
    let dir = root().join("tests/golden");
    let names: Vec<String> = references()
        .into_iter()
        .chain(["cornell_spell".to_owned(), "iso_arena".to_owned()])
        .collect();
    for name in names {
        let (image, reference) = concordia_tests::reference::render_with(
            &name,
            None,
            &dir,
            "vsm",
            Some(json!({"technique": "probes"})),
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        let score = flip_score(&reference, &image).unwrap();
        println!("baseline {name}: probes FLIP mean {:.4}", score.mean);
        assert!(
            score.mean < 0.5,
            "{name}: probe GI is far from the reference: {score:?}"
        );
    }
}
