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

/// The scenes with indirect-only references (M9 9.6c; fog hall's come with its fog in 9.8a).
const INDIRECT_SCENES: [&str; 4] = ["atrium", "dark_room", "door", "gallery"];

/// Every indirect-only reference.
fn indirect_references() -> Vec<String> {
    INDIRECT_SCENES
        .iter()
        .flat_map(|s| {
            [
                format!("m9_{s}_eye_indirect"),
                format!("m9_{s}_iso_indirect"),
            ]
        })
        .collect()
}

/// Frames Photon renders at a view before it is compared (its gather blends over frames).
const SETTLE_FRAMES: u32 = 64;

/// The gate's bars and known gaps (`tests/golden/m4_reference/m9_quality_gaps.ron`; M9 9.6c, the
/// gaps M7 7.0d's).
fn gaps() -> concordia_tests::known_gap::GateGaps {
    let path = root().join("tests/golden/m4_reference/m9_quality_gaps.ron");
    let text = std::fs::read_to_string(&path).unwrap();
    concordia_tests::known_gap::GateGaps::from_text(&text).unwrap()
}

/// Judges every view's `value` against bar `bar` on this tracing path, printing each verdict and
/// failing with all the views that failed.
fn judge_all(bar: &str, values: &[(String, f32)]) {
    let gaps = gaps();
    let b = gaps.bar(bar).unwrap();
    let known = b.gaps(per_tracing([true, false]));
    let failed: Vec<String> = values
        .iter()
        .filter_map(|(name, value)| {
            match concordia_tests::known_gap::judge(
                name,
                *value,
                b.limit,
                known.get(name),
                gaps.margin,
            ) {
                Ok(note) => {
                    println!("{bar} {note}");
                    None
                }
                Err(e) => Some(e),
            }
        })
        .collect();
    assert!(failed.is_empty(), "{bar}: {failed:#?}");
}

/// Which of a `[hardware, software]` pair applies: Photon traces in hardware where the device
/// (with `CONCORDIA_CAPS_MASK`'s features hidden) accelerates ray queries.
fn per_tracing<T: Copy>(pair: [T; 2]) -> T {
    use concordia_rhi_select::{CAPS_MASK_ENV, choose_from_env, mask_from, probe};
    let backend = choose_from_env(Default::default()).expect("a valid CONCORDIA_BACKEND");
    let mask = mask_from(std::env::var(CAPS_MASK_ENV).ok().as_deref()).expect("a valid mask");
    let caps = probe(backend).expect("a device").masked(&mask);
    match caps.ray_tracing && caps.hw_ray_tracing {
        true => pair[0],
        false => pair[1],
    }
}

/// The renderer's FLIP against reference `name` with GI `technique`, after the frames it needs.
fn gi_flip(name: &str, technique: &str) -> concordia_testkit::golden::FlipScore {
    std::env::set_current_dir(root()).unwrap();
    let frames = match technique {
        "photon" => SETTLE_FRAMES,
        _ => 1,
    };
    let (image, reference) = concordia_tests::reference::render_with_frames(
        name,
        None,
        &root().join("tests/golden"),
        ("vsm", Some(json!({"technique": technique}))),
        frames,
    )
    .unwrap_or_else(|e| panic!("{name}: {e}"));
    concordia_tests::reference::keep(
        "m9_quality",
        &format!("{name}_{technique}"),
        &reference,
        &image,
    );
    concordia_testkit::golden::flip_score(&reference, &image).unwrap()
}

#[test]
fn m9_indirect_references_are_blessed() {
    let store = golden();
    for name in indirect_references() {
        let file = store
            .reference(&name)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(file.indirect, "{name} holds indirect light only");
        assert!(file.blessed.is_some(), "{name} is blessed");
    }
}

/// The gaps file names only the gate's bars and indirect views, each owned by a plan step.
#[test]
fn m9_quality_gaps_name_gate_views() {
    let gaps = gaps();
    let views = indirect_references();
    for (bar, b) in &gaps.bars {
        assert!(["indirect", "contact"].contains(&bar.as_str()), "{bar}");
        for (name, gap) in b.hardware.iter().chain(&b.software) {
            assert!(views.contains(name), "{bar}: {name} is no gate view");
            assert!(!gap.plan.is_empty(), "{bar}: {name} names its plan step");
        }
    }
}

/// Photon's indirect light against the path tracer's (mean FLIP ≤ 0.08, the plan's bar) on every
/// view, the known gaps held to their records.
#[test]
fn photon_gi_matches_path_traced_indirect() {
    let values: Vec<(String, f32)> = indirect_references()
        .into_iter()
        .map(|name| {
            let score = gi_flip(&name, "photon");
            (name, score.mean)
        })
        .collect();
    judge_all("indirect", &values);
}

/// Near contact (the gallery's objects on its floor, the dark room's furniture) Photon's indirect
/// light is closer to the path tracer's than the probes' (9.6's list, moved to 9.6c): Photon's
/// FLIP minus the probes' at most 0, the known gaps held to their records.
#[test]
fn photon_beats_ddgi_on_contact_gi() {
    let values: Vec<(String, f32)> = ["m9_gallery_iso_indirect", "m9_dark_room_iso_indirect"]
        .into_iter()
        .map(|name| {
            let (photon, probes) = (gi_flip(name, "photon"), gi_flip(name, "probes"));
            println!(
                "contact {name}: photon {:.4}, probes {:.4}",
                photon.mean, probes.mean
            );
            (name.to_owned(), photon.mean - probes.mean)
        })
        .collect();
    judge_all("contact", &values);
}

/// Photon's and the probes' FLIP against every gate reference, full and indirect, printed for the
/// plan's record (`CONCORDIA_CAPS_MASK=ray_tracing` for the software path); a sanity bound only.
#[test]
fn m9_photon_and_probe_measurements() {
    let names = references()
        .into_iter()
        .filter(|n| !n.starts_with("m9_fog_hall"))
        .chain(indirect_references());
    measure(names);
}

/// As [`m9_photon_and_probe_measurements`] on M4's references in gate item 1 (P11).
#[test]
fn m9_photon_and_probe_measurements_on_m4_scenes() {
    measure(["cornell_spell".to_owned(), "iso_arena".to_owned()].into_iter());
}

/// Photon's sanity bound, tracing in hardware and in software (where the atrium's walls, at 0.54
/// in 9.6c, are M7 7.0d's).
const PHOTON_SANE: [f32; 2] = [0.5, 0.6];

/// Prints Photon's and the probes' FLIP against each of `names`; Photon's must be sane.
fn measure(names: impl Iterator<Item = String>) {
    let sane = per_tracing(PHOTON_SANE);
    for name in names {
        let (photon, probes) = (gi_flip(&name, "photon"), gi_flip(&name, "probes"));
        println!(
            "measure {name}: photon {:.4} probes {:.4}",
            photon.mean, probes.mean
        );
        assert!(
            photon.mean < sane,
            "{name}: Photon is far from the reference: {photon:?}"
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
