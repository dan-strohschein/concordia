//! M9 gate: the fog hall (P11's fifth scene: volumetric fog with a translucent screen; M9
//! 9.10a2). Its fog and screen are in the scene, its fog renders (the fogged frame is nearer the
//! path tracer's than the same frame without fog), and Photon's full frame matches the path
//! tracer's within the scene's tolerance on both tracing paths, as the other scenes' do.

use std::path::Path;

use concordia_rhi::CapsMask;
use concordia_testkit::golden::{RgbaImage, Tolerances, flip_score};
use concordia_tests::scene_build::SceneBuilder;
use serde_json::{Value, json};

/// The fog hall's references: eye level (the scene camera) and the high corner view.
const VIEWS: [&str; 2] = ["m9_fog_hall_eye", "m9_fog_hall_iso"];

/// Frames Photon renders at a view before it is compared (as `m9_quality`'s).
const SETTLE_FRAMES: u32 = 64;

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))
}

fn golden() -> std::path::PathBuf {
    root().join("tests/golden")
}

/// Whether a device runs here.
fn gpu() -> bool {
    use concordia_rhi_select::{choose_from_env, probe};
    choose_from_env(Default::default()).is_ok_and(|b| probe(b).is_ok())
}

/// Reference `name`'s tolerance (`tests/golden/m4_reference/tolerances.ron`).
fn tolerance(name: &str) -> f32 {
    let text = std::fs::read_to_string(golden().join("m4_reference/tolerances.ron")).unwrap();
    let tolerances: Tolerances = concordia_scene::read_document(&text).unwrap();
    tolerances.goldens[name].mean
}

/// The fog hall's bar and known gaps (`tests/golden/m4_reference/m9_fog_hall_gaps.ron`; the gaps
/// M7 7.0d's).
fn gaps() -> concordia_tests::known_gap::GateGaps {
    let text = std::fs::read_to_string(golden().join("m4_reference/m9_fog_hall_gaps.ron")).unwrap();
    concordia_tests::known_gap::GateGaps::from_text(&text).unwrap()
}

/// The gaps file's bars: the full frame's at the scene's tolerance, and fog's (the fogged frame's
/// FLIP over the clear frame's) at 1; each names only the fog hall's views.
#[test]
fn fog_hall_gaps_name_its_views_at_its_tolerance() {
    let gaps = gaps();
    assert_eq!(gaps.bars.len(), 2, "two bars");
    let bar = gaps.bar("fog_hall").unwrap();
    for name in VIEWS {
        assert_eq!(bar.limit, tolerance(name), "{name}'s tolerance is the bar");
    }
    assert_eq!(
        gaps.bar("fog_over_clear").unwrap().limit,
        1.0,
        "fog may not move the frame away"
    );
    for bar in gaps.bars.values() {
        for (name, gap) in bar.hardware.iter().chain(&bar.software) {
            assert!(VIEWS.contains(&name.as_str()), "{name} is no fog hall view");
            assert!(!gap.plan.is_empty(), "{name} names its plan step");
        }
    }
}

/// The fog hall holds a fog (a `Fog` with density) and a blended screen standing in the hall.
#[test]
fn fog_hall_has_its_fog_and_translucent_screen() {
    let project = root().join("examples/m9-photon");
    let mut b = SceneBuilder::open(&project, "tool:m9-gate", "m9-gate").unwrap();
    b.call(
        "scene.open",
        json!({"path": "scenes/fog_hall.scene.ron", "discard": true}),
    )
    .unwrap();
    let fog = b.call("query.run", json!({"with": ["Fog"]})).unwrap();
    let rows = fog["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "one fog: {fog}");
    let density = rows[0]["components"]["Fog"]["density"].as_f64().unwrap();
    assert!(density > 0.0, "the fog has density: {fog}");
    let screen = b
        .call(
            "query.run",
            json!({"with": ["MeshRenderer"],
                "where": [{"path": "Name", "op": "eq", "value": "Screen"}]}),
        )
        .unwrap();
    let material = screen["rows"][0]["components"]["MeshRenderer"]["material"]
        .as_str()
        .unwrap_or_else(|| panic!("the hall has its screen: {screen}"))
        .to_owned();
    let file = std::fs::read_to_string(project.join("materials/screen.material.ron")).unwrap();
    assert!(file.contains("alpha_mode: Blend"), "the screen blends");
    let sidecar =
        std::fs::read_to_string(project.join("materials/screen.material.ron.import.ron")).unwrap();
    let id = material.trim_start_matches("asset:");
    assert!(sidecar.contains(id), "the screen wears screen.material.ron");
}

/// The view of reference `name` rendered with Photon and `fog` (`render.set_fog` `enabled`), and
/// the blessed reference.
fn render_fog(name: &str, fog: bool) -> (RgbaImage, RgbaImage) {
    let (mut file, reference) = concordia_tests::reference::reference_of(name, &golden()).unwrap();
    file.project = root().join(&file.project).display().to_string();
    let calls: [(&str, Value); 4] = [
        ("render.set_temporal", json!({"backend": "off"})),
        ("render.set_shadows", json!({"technique": "vsm"})),
        ("render.set_gi", json!({"technique": "photon"})),
        ("render.set_fog", json!({"enabled": fog})),
    ];
    let (image, _) =
        concordia_tests::reference::render_settled(&file, &calls, SETTLE_FRAMES).unwrap();
    (image, reference)
}

/// The fog renders: the fogged frame differs from the unfogged one and is the nearer of the two
/// to the path tracer's (which traces the scene's `Fog`), in both views: its FLIP over the clear
/// frame's within the gaps file's `fog_over_clear` bar, known gaps held to their records.
#[test]
fn fog_hall_fog_renders_and_brings_the_frame_nearer_the_path_tracer() {
    if !gpu() {
        return;
    }
    let gaps = gaps();
    let bar = gaps.bar("fog_over_clear").unwrap();
    let chosen = concordia_rhi_select::choose_from_env(Default::default()).unwrap();
    let backend = format!("{chosen:?}").to_lowercase();
    let hardware = {
        let caps = concordia_rhi_select::probe(chosen).unwrap();
        caps.ray_tracing && caps.hw_ray_tracing
    };
    let mut failed = Vec::new();
    for name in VIEWS {
        let (fogged, reference) = render_fog(name, true);
        let (clear, _) = render_fog(name, false);
        concordia_tests::reference::keep(
            "m9_fog_hall",
            &format!("{name}_fog"),
            &reference,
            &fogged,
        );
        concordia_tests::reference::keep(
            "m9_fog_hall",
            &format!("{name}_no_fog"),
            &reference,
            &clear,
        );
        let change = flip_score(&clear, &fogged).unwrap().mean;
        let (with, without) = (
            flip_score(&reference, &fogged).unwrap().mean,
            flip_score(&reference, &clear).unwrap().mean,
        );
        println!("fog {name}: fog changes {change:.4}; FLIP {with:.4} with, {without:.4} without");
        assert!(change > 0.02, "{name}: the fog shows ({change})");
        let ratio = with / without.max(f32::EPSILON);
        let known = bar.gap(name, hardware, &backend);
        match concordia_tests::known_gap::judge(name, ratio, bar.limit, known, gaps.margin) {
            Ok(note) => println!("fog over clear {note}"),
            Err(e) => failed.push(format!("the fogged frame nearer the reference: {e}")),
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// Photon's full frame against the path tracer's, on both tracing paths (hardware where the
/// device has it, and ray tracing masked): mean FLIP within the scene's tolerance, the known gaps
/// held to their records.
#[test]
fn fog_hall_matches_path_traced_on_both_tracing_paths() {
    if !gpu() {
        return;
    }
    std::env::set_current_dir(root()).unwrap();
    let mut paths = vec![(
        "software",
        CapsMask {
            ray_tracing: true,
            ..CapsMask::default()
        },
    )];
    let hardware = {
        use concordia_rhi_select::{choose_from_env, probe};
        let caps = probe(choose_from_env(Default::default()).unwrap()).unwrap();
        caps.ray_tracing && caps.hw_ray_tracing
    };
    if hardware {
        paths.insert(0, ("hardware", CapsMask::default()));
    }
    let gaps = gaps();
    let bar = gaps.bar("fog_hall").unwrap();
    let mut failed = Vec::new();
    for (path, mask) in paths {
        for name in VIEWS {
            let (image, reference, stats) = concordia_tests::reference::render_masked(
                name,
                &golden(),
                ("vsm", Some(json!({"technique": "photon"}))),
                SETTLE_FRAMES,
                &mask,
            )
            .unwrap_or_else(|e| panic!("{path} {name}: {e}"));
            concordia_tests::reference::keep(
                "m9_fog_hall",
                &format!("{name}_{path}"),
                &reference,
                &image,
            );
            let score = flip_score(&reference, &image).unwrap();
            println!(
                "fog hall {path} {name}: FLIP mean {:.4} p99 {:.4}; GI {} at {}",
                score.mean,
                score.p99,
                stats["frame"]["gi"]["technique"],
                stats["frame"]["gi"]["tier"]
            );
            let known = bar.gaps(path == "hardware").get(name);
            match concordia_tests::known_gap::judge(name, score.mean, bar.limit, known, gaps.margin)
            {
                Ok(note) => println!("fog hall {path} {note}"),
                Err(e) => failed.push(format!("{path} {e}")),
            }
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}
