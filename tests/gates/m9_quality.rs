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
    try_gi_flip(name, technique).unwrap_or_else(|e| panic!("{e}"))
}

/// As [`gi_flip`], with why the view couldn't be rendered.
fn try_gi_flip(
    name: &str,
    technique: &str,
) -> Result<concordia_testkit::golden::FlipScore, String> {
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
    .map_err(|e| format!("{name}: {e}"))?;
    concordia_tests::reference::keep(
        "m9_quality",
        &format!("{name}_{technique}"),
        &reference,
        &image,
    );
    concordia_testkit::golden::flip_score(&reference, &image).map_err(|e| format!("{name}: {e}"))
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

/// The gaps file names only the gate's bars and their views (indirect views; the reflection
/// comparisons' objects in the gallery's views), each owned by a plan step.
#[test]
fn m9_quality_gaps_name_gate_views() {
    let gaps = gaps();
    for (bar, b) in &gaps.bars {
        let views = match bar.as_str() {
            "indirect" | "contact" => indirect_references(),
            "full" => full_references(),
            "vs_probes" => VS_PROBES.iter().map(|&n| n.to_owned()).collect(),
            "mirror" => reflection_views(&[MIRROR]),
            "glossy" => reflection_views(&GLOSSY),
            _ => panic!("{bar} is no gate bar"),
        };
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

/// The scenes full-frame quality is judged on (the plan's gate item 1: atrium, dark room, gallery).
const FULL_SCENES: [&str; 3] = ["atrium", "dark_room", "gallery"];

/// Every full-light reference of [`FULL_SCENES`].
fn full_references() -> Vec<String> {
    FULL_SCENES
        .iter()
        .flat_map(|s| [format!("m9_{s}_eye"), format!("m9_{s}_iso")])
        .collect()
}

/// Photon's full frame against the path tracer's (mean FLIP ≤ 0.10, the plan's bar) on the atrium,
/// dark room and gallery views, the known gaps held to their records (M9 9.10).
#[test]
fn photon_full_frame_matches_path_traced() {
    let values: Vec<(String, f32)> = full_references()
        .into_iter()
        .map(|name| {
            let score = gi_flip(&name, "photon");
            (name, score.mean)
        })
        .collect();
    judge_all("full", &values);
}

/// The views Photon must beat the probes on by 30% (P11: the atrium, and M4's `cornell_spell` and
/// `iso_arena`, whose isometric camera is the reference port's).
const VS_PROBES: [&str; 4] = [
    "m9_atrium_eye",
    "m9_atrium_iso",
    "cornell_spell",
    "iso_arena",
];

/// `FLIP(Photon) ≤ 0.7 × FLIP(probes)` against the full-light references (gate item 1, P11), as
/// Photon's mean FLIP minus 0.7 × the probes' on the same device and tracing path (at most 0, so
/// the noise margin stays in FLIP units), the known gaps held to their records (M9 9.10). Every
/// view that renders is judged before a view that can't fails the test.
#[test]
fn photon_beats_probes_by_thirty_percent() {
    let mut unrendered = Vec::new();
    let values: Vec<(String, f32)> = VS_PROBES
        .into_iter()
        .filter_map(|name| {
            let scores =
                try_gi_flip(name, "photon").and_then(|p| Ok((p, try_gi_flip(name, "probes")?)));
            let (photon, probes) = scores.map_err(|e| unrendered.push(e)).ok()?;
            println!(
                "vs_probes {name}: photon {:.4}, probes {:.4}, ratio {:.3}",
                photon.mean,
                probes.mean,
                photon.mean / probes.mean
            );
            Some((name.to_owned(), photon.mean - PROBE_FACTOR * probes.mean))
        })
        .collect();
    judge_all("vs_probes", &values);
    assert!(unrendered.is_empty(), "vs_probes: {unrendered:#?}");
}

/// Photon's FLIP may be at most this share of the probes' (gate item 1).
const PROBE_FACTOR: f32 = 0.7;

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

/// A reflective object of the gallery (M9 9.7d): its name in the gate's views, and its
/// material's first closure as the `roughness_metallic` view shows it (roughness, metallic).
#[derive(Debug, Clone, Copy)]
struct Reflector {
    name: &'static str,
    roughness: f32,
    metallic: f32,
}

/// The gallery's mirror (`mirror.material.ron`).
const MIRROR: Reflector = Reflector {
    name: "mirror",
    roughness: 0.02,
    metallic: 1.0,
};

/// The gallery's glossy ball and its clear-coated block (the coat's roughness: 0.1 over the
/// paint's 0.55; `glossy.material.ron`, `coated.material.ron`).
const GLOSSY: [Reflector; 2] = [
    Reflector {
        name: "glossy_ball",
        roughness: 0.15,
        metallic: 0.0,
    },
    Reflector {
        name: "coated_block",
        roughness: 0.1,
        metallic: 0.0,
    },
];

/// The gallery's references the reflections are compared on (9.0b6's, full light).
const GALLERY_VIEWS: [&str; 2] = ["m9_gallery_eye", "m9_gallery_iso"];

/// Pixels dropped round an object's silhouette, where the path tracer's antialiasing mixes in
/// what lies behind and FLIP's filters spread the edge.
const SILHOUETTE: u32 = 2;

/// Fewest pixels an object must cover in a view to be scored there.
const MIN_OBJECT_PIXELS: usize = 400;

/// Each of `objects` in each gallery view, as the gate names it (`<view>:<object>`).
fn reflection_views(objects: &[Reflector]) -> Vec<String> {
    GALLERY_VIEWS
        .iter()
        .flat_map(|v| objects.iter().map(move |o| format!("{v}:{}", o.name)))
        .collect()
}

/// `object`'s pixels in a `roughness_metallic` view, its silhouette left out.
fn object_mask(
    view: &concordia_testkit::golden::RgbaImage,
    object: Reflector,
    at: &str,
) -> concordia_tests::object_mask::Mask {
    let mask =
        concordia_tests::object_mask::Mask::of_material(view, object.roughness, object.metallic)
            .eroded(SILHOUETTE);
    assert!(
        mask.count() >= MIN_OBJECT_PIXELS,
        "{at}:{}: {} pixels found, at least {MIN_OBJECT_PIXELS} expected",
        object.name,
        mask.count()
    );
    mask
}

/// Photon's mean FLIP against the gallery's references over each of `objects`' pixels (its
/// reflections and its own shading), per view, after the frames Photon settles in.
fn reflection_flips(objects: &[Reflector]) -> Vec<(String, f32)> {
    std::env::set_current_dir(root()).unwrap();
    let mut values = Vec::new();
    for name in GALLERY_VIEWS {
        let (image, reference, views) = concordia_tests::reference::render_with_views(
            name,
            None,
            &root().join("tests/golden"),
            ("vsm", Some(json!({"technique": "photon"}))),
            SETTLE_FRAMES,
            &["roughness_metallic"],
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        concordia_tests::reference::keep("m9_reflections", name, &reference, &image);
        for object in objects {
            let mask = object_mask(&views[0], *object, name);
            let at = format!("{name}:{}", object.name);
            concordia_tests::reference::keep(
                "m9_reflections",
                &format!("{name}_{}_mask", object.name),
                &mask.image(),
                &mask.image(),
            );
            let score =
                concordia_testkit::golden::flip_score_masked(&reference, &image, mask.pixels())
                    .unwrap();
            println!(
                "{at}: FLIP mean {:.4} p99 {:.4} over {} pixels",
                score.mean,
                score.p99,
                mask.count()
            );
            values.push((at, score.mean));
        }
    }
    values
}

/// The mirror's reflections against the path tracer's (mean FLIP ≤ 0.05 over its pixels, the
/// plan's bar) in both gallery views, the known gaps held to their records.
#[test]
fn mirror_reflection_matches_path_traced() {
    judge_all("mirror", &reflection_flips(&[MIRROR]));
}

/// The glossy ball's and the clear-coated block's reflections against the path tracer's (mean
/// FLIP ≤ 0.08 over each one's pixels) in both gallery views, the known gaps held to their records.
#[test]
fn glossy_reflection_matches_path_traced() {
    judge_all("glossy", &reflection_flips(&GLOSSY));
}

/// The gallery references are quiet enough over each reflective object to judge its bar: the
/// blessing's second seed differs from the blessed image by at most half the object's bar there.
#[test]
fn m9_reflection_references_are_quiet_enough() {
    std::env::set_current_dir(root()).unwrap();
    let golden = root().join("tests/golden");
    let bars = gaps();
    let objects = [
        (MIRROR, "mirror"),
        (GLOSSY[0], "glossy"),
        (GLOSSY[1], "glossy"),
    ];
    for name in GALLERY_VIEWS {
        let (_, reference, views) = concordia_tests::reference::render_with_views(
            name,
            None,
            &golden,
            ("vsm", None),
            1,
            &["roughness_metallic"],
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        let second = concordia_tests::reference::trace_noise_seed(name, &golden)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let full = concordia_testkit::golden::flip_score(&reference, &second).unwrap();
        println!("noise {name}: whole frame {:.4}", full.mean);
        for (object, bar) in objects {
            let mask = object_mask(&views[0], object, name);
            let noise =
                concordia_testkit::golden::flip_score_masked(&reference, &second, mask.pixels())
                    .unwrap();
            let limit = bars.bar(bar).unwrap().limit * 0.5;
            println!(
                "noise {name}:{}: {:.4} (limit {limit:.3})",
                object.name, noise.mean
            );
            assert!(
                noise.mean <= limit,
                "{name}:{}: the reference's noise {:.4} over the object is over half its bar",
                object.name,
                noise.mean
            );
        }
    }
}
