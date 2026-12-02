//! M10 gate item 3 (quality against the path tracer, direct light only): every gate view's mean
//! FLIP within the bar in `tests/golden/m4_reference/m10_quality_gaps.ron` (misses are known
//! gaps for M7); the glass hall's coloured and translucent shadows, its fog shadowed through the
//! screen, its cut-out foliage's shadow and particle shadows (10.3, 10.3b); and the rubble's
//! sized-light penumbrae (10.4).

use std::path::PathBuf;

use concordia_testkit::golden::{RgbaImage, flip_score};
use concordia_tests::known_gap::{GateGaps, judge};
use concordia_tests::shadow_gate::{
    GateScene, Looking, Opened, Settings, gpu, luminance, mean_rgb, needs, pixel_of, skip_on_csm,
    smoke_lets_through, smoke_through, stained_glass_tints_the_floor, view, vsm_unavailable,
};
use serde_json::json;

/// The gate's references (`tests/golden/m4_reference/<name>.png`, `just bless-reference <name>`).
const VIEWS: [&str; 6] = [
    "m10_lantern_hall_eye",
    "m10_lantern_hall_iso",
    "m10_spell_arena_iso",
    "m10_glass_hall_eye",
    "m10_glass_hall_iso",
    "m10_rubble_close",
];

/// A crop's mean luminance may differ from the reference's by this factor either way.
const CROP_RATIO: f32 = 1.25;

fn golden() -> PathBuf {
    concordia_tests::repo_root().join("tests/golden")
}

/// The bars and known gaps.
fn gaps() -> GateGaps {
    let path = golden().join("m4_reference/m10_quality_gaps.ron");
    GateGaps::from_text(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The backend under test, as the gaps file keys it.
fn backend() -> String {
    let b = concordia_rhi_select::choose_from_env(Default::default()).expect("a backend");
    format!("{b:?}").to_lowercase()
}

/// Reference `name`'s view (eye, target, vertical field of view in degrees) and size.
fn reference_view(name: &str) -> (Looking, (u32, u32), RgbaImage) {
    let (file, reference) = concordia_tests::reference::reference_of(name, &golden()).unwrap();
    let v = file.view.unwrap_or_else(|| panic!("{name} names its view"));
    let looking = (v.eye, v.target, v.fov_y_degrees);
    (looking, (file.width, file.height), reference)
}

/// Every gate view's mean FLIP against its reference, within the bar or a known gap. Skipped where
/// VSM is masked off: every view is lit by shadowed local lights, which the CSM fallback leaves
/// unshadowed (counted by `m10_gate_scenes_load_headless`).
#[test]
fn m10_views_match_the_path_tracer() {
    if !gpu() {
        return;
    }
    if let Some(reason) = vsm_unavailable() {
        skip_on_csm(
            "every view's FLIP against the path tracer (local lights)",
            reason,
        );
        return;
    }
    std::env::set_current_dir(concordia_tests::repo_root()).unwrap();
    let gaps = gaps();
    let bar = gaps.bar("shadows").unwrap();
    let mut failed = Vec::new();
    for name in VIEWS {
        let (image, reference) =
            concordia_tests::reference::render_against(name, &golden(), "vsm").unwrap();
        concordia_tests::reference::keep("m10_quality", name, &reference, &image);
        let score = flip_score(&reference, &image).unwrap();
        println!(
            "m10 item 3 {name}: FLIP mean {:.4} p99 {:.4}",
            score.mean, score.p99
        );
        let known = bar.on_backend(&backend()).get(name);
        match judge(name, score.mean, bar.limit, known, gaps.margin) {
            Ok(note) => println!("m10 item 3 {note}"),
            Err(e) if name.starts_with("m10_glass_hall") => {
                failed.push(needs(
                    "10.3",
                    &format!("translucent and coloured shadows: {e}"),
                ));
            }
            Err(e) => failed.push(e),
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// The mean luminance of the pixels `image` shows of world `points`.
fn crop(image: &RgbaImage, looking: Looking, points: &[[f32; 3]]) -> f32 {
    let size = (image.width(), image.height());
    let pixels: Vec<(u32, u32)> = points
        .iter()
        .filter_map(|p| pixel_of(looking, size, *p))
        .collect();
    luminance(mean_rgb(image, &pixels).unwrap_or([0.0; 3]))
}

/// Points on a vertical grid at `x` over y in `ys` and z in `zs` (the air beside the screen).
fn grid_x(x: f32, ys: (f32, f32), zs: (f32, f32)) -> Vec<[f32; 3]> {
    let lerp = |(a, b): (f32, f32), i: u32| a + (b - a) * i as f32 / 7.0;
    (0..8)
        .flat_map(|i| (0..8).map(move |j| [x, lerp(ys, i), lerp(zs, j)]))
        .collect()
}

/// Whether crops `got` and `want` agree within [`CROP_RATIO`].
fn agrees(got: f32, want: f32) -> bool {
    got <= want * CROP_RATIO && got >= want / CROP_RATIO
}

/// The glass hall's translucent shadows: the stained glass tints the floor, the fog behind the
/// screen is as bright as the path tracer's (lit through it), the foliage's shadow on the floor is
/// dappled as the path tracer's, and the smoke puff's particles shade the amber beam by
/// (1 − alpha)^n (analytic: the path tracer has no particles). Where VSM is masked off, the
/// fallback is counted and the spot-lit foliage is skipped; the sun's checks all run on CSM.
#[test]
fn m10_glass_hall_translucent_shadows() {
    if !gpu() {
        return;
    }
    let csm = vsm_unavailable();
    let mut o = Opened::open(GateScene::GlassHall, &Settings::default()).unwrap();
    let mut failed = Vec::new();
    let (tinted, note) = stained_glass_tints_the_floor(&mut o);
    println!("m10 item 3 stained glass: {note}");
    if let Some(reason) = csm {
        o.assert_csm_fallback(reason);
    }
    if !tinted {
        failed.push(needs(
            "10.3",
            &format!("the stained glass's shadow isn't coloured ({note})"),
        ));
    }
    let (eye_view, size, reference) = reference_view("m10_glass_hall_eye");
    let image = o
        .frame(size, Some(&view(eye_view.0, eye_view.1, eye_view.2)), None)
        .unwrap();
    let fog = grid_x(4.2, (0.6, 2.8), (-3.4, -0.6));
    let (got, want) = (
        crop(&image, eye_view, &fog),
        crop(&reference, eye_view, &fog),
    );
    println!("m10 item 3 fog behind the screen: {got:.4} against the path tracer's {want:.4}");
    if !agrees(got, want) {
        failed.push(needs(
            "10.3",
            &format!("the fog behind the screen is {got:.4}, the path tracer's {want:.4} (the screen doesn't shadow the fog by its transmittance)"),
        ));
    }
    match csm {
        None => foliage_shadow(&mut o, &mut failed),
        Some(reason) => skip_on_csm("the foliage's shadow (a spot light's)", reason),
    }
    // Particle shadows (10.3b): the smoke puff over the amber beam lets (1 − alpha)^n through,
    // on VSM and CSM. The references are path-traced without particles; the smoke shows only in
    // play frames, so the reference views above (edit frames) hold no smoke.
    let want = smoke_through();
    for technique in ["vsm", "csm"] {
        o.call("render.set_shadows", json!({"technique": technique}))
            .unwrap();
        let (rgb, got) = smoke_lets_through(&mut o).unwrap();
        println!(
            "m10 item 3 particle shadow ({technique}): luminance {got:.4} (per channel {rgb:?}) against {want:.4}"
        );
        if (got - want).abs() > 0.05 * want {
            failed.push(needs(
                "10.3b",
                &format!("the smoke lets {got:.4} through on {technique}, {want:.4} wanted"),
            ));
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// The foliage's shadow on the west wall (the spot's) against the path tracer's, pushing a miss
/// to `failed`.
fn foliage_shadow(o: &mut Opened, failed: &mut Vec<String>) {
    let (iso_view, size, reference) = reference_view("m10_glass_hall_iso");
    let image = o
        .frame(size, Some(&view(iso_view.0, iso_view.1, iso_view.2)), None)
        .unwrap();
    // The spot casts the panels' shadow low on the west wall (x = -8, 0.3–0.9 m up).
    let leaves = grid_x(-7.98, (0.3, 0.9), (-4.4, 0.8));
    let (got, want) = (
        crop(&image, iso_view, &leaves),
        crop(&reference, iso_view, &leaves),
    );
    println!("m10 item 3 foliage shadow: {got:.4} against the path tracer's {want:.4}");
    if !agrees(got, want) {
        failed.push(needs(
            "10.3",
            &format!("the cut-out foliage's shadow is {got:.4}, the path tracer's {want:.4} (alpha-masked casters shadow solid)"),
        ));
    }
}

/// The rubble's sized-light penumbrae: the frame under the 0.4 m lights is nearer the path
/// tracer's than the same frame under point lights by at least half the difference (PCSS
/// under-softens here, M4 4.7d; SMRT is 10.4's). Where VSM is masked off, the rubble's eight
/// lights are counted unshadowed by the CSM fallback and the penumbrae are skipped.
#[test]
fn m10_rubble_sized_lights_soften_as_the_path_tracer() {
    if !gpu() {
        return;
    }
    let name = "m10_rubble_close";
    let (looking, size, reference) = reference_view(name);
    let (file, _) = concordia_tests::reference::reference_of(name, &golden()).unwrap();
    let noise = file.blessed.as_ref().map_or(0.0, |b| b.noise.mean);
    let shown = view(looking.0, looking.1, looking.2);
    let mut o = Opened::open(GateScene::Rubble, &Settings::default()).unwrap();
    let soft = o.frame(size, Some(&shown), None).unwrap();
    if let Some(reason) = vsm_unavailable() {
        o.assert_csm_fallback(reason);
        skip_on_csm(
            "the rubble's sized-light penumbrae against the path tracer",
            reason,
        );
        return;
    }
    for light in (0..4).map(|i| format!("Spot {i}")) {
        o.patch(&light, "SpotLight", json!({"source_radius": 0.0}))
            .unwrap();
    }
    for light in (0..4).map(|i| format!("Point {i}")) {
        o.patch(&light, "PointLight", json!({"source_radius": 0.0}))
            .unwrap();
    }
    let hard = o.frame(size, Some(&shown), None).unwrap();
    let (soft_flip, hard_flip) = (
        flip_score(&reference, &soft).unwrap().mean,
        flip_score(&reference, &hard).unwrap().mean,
    );
    // One definition of "sized lights soften as the path tracer" for M10 (the lead, 2026-12-01):
    // FLIP(sized) / FLIP(hard) <= 0.8, M4's courtyard margin and 10.4's `smrt_over_hard`, judged
    // through the known gaps (`rubble_over_hard`). It replaced 10.0's first bar (half the hard
    // FLIP), which no plan named and which M4's and 10.4's bars didn't share.
    let gaps = gaps();
    let bar = gaps.bar("rubble_over_hard").unwrap();
    let ratio = soft_flip / hard_flip.max(noise).max(f32::EPSILON);
    println!(
        "m10 item 3 rubble: FLIP soft {soft_flip:.4}, hard {hard_flip:.4}, noise {noise:.4}; ratio {ratio:.4}, bar {}",
        bar.limit
    );
    let known = bar.on_backend(&backend()).get(name);
    match judge(name, ratio, bar.limit, known, gaps.margin) {
        Ok(note) => println!("m10 item 3 {note}"),
        Err(e) => panic!("{}", needs("10.4", &format!("sized-light penumbrae: {e}"))),
    }
}
