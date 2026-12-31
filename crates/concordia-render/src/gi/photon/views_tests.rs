//! GI's tiers, debug views and per-pass stats (M9 9.9b), on a small lit room of boxes: each view
//! mode has a golden plus structural checks, each tier runs what it names, and every Photon pass
//! is reported and timed.

use concordia_core::math::{Quat, Vec3};
use concordia_rhi::GpuTiming;

use super::test_support::{Boxes, known_gap};
use crate::gi::{Gi, GiTechnique, GiTier};
use crate::{Image, PointLight, Renderer, View, ViewMode};

const SIZE: (u32, u32) = (160, 96);
/// Frames to settle before the views are taken.
const SETTLE: u32 = 40;
const FLOOR_AT: Vec3 = Vec3::new(1.2, 0.0, 1.2);
const BOX_FACE_AT: Vec3 = Vec3::new(-1.0, 0.5, 0.5);
/// A point on the floor every view sees well, and one on the box's camera-facing side.
fn view() -> View {
    View {
        eye: Vec3::new(0.0, 3.0, 4.5),
        target: Vec3::new(0.0, 0.4, 0.0),
        projection: Default::default(),
    }
}

/// A renderer running Photon at `tier`, or `None` without a device.
fn photon(tier: GiTier) -> Option<Renderer> {
    let device = crate::test_gpu::device()?;
    let mut r = Renderer::new(device, Box::new(crate::test_gpu::compiler())).unwrap();
    r.set_gi(Gi {
        technique: GiTechnique::photon,
        tier: Some(tier),
        ..Gi::default()
    })
    .unwrap();
    Some(r)
}

/// A floor, a back wall and a box, lit by the sun and a point light (the default camera's
/// exposure is a sunny day's).
fn room() -> Boxes {
    let mut boxes = Boxes::new();
    let grey = boxes.material("grey", 0.6, 0.0);
    let red = boxes.material("red", 0.8, 0.0);
    boxes.block(&grey, Vec3::new(0.0, -0.1, 0.0), Vec3::new(8.0, 0.2, 8.0));
    boxes.block(&grey, Vec3::new(0.0, 1.5, -2.1), Vec3::new(8.0, 3.0, 0.2));
    boxes.block(&red, Vec3::new(-1.0, 0.5, 0.0), Vec3::ONE);
    let light = boxes.spawn_at(Vec3::new(0.5, 2.2, 0.5), Quat::IDENTITY);
    let point = PointLight {
        intensity_lumens: 400_000.0,
        range: 12.0,
        ..Default::default()
    };
    boxes.world.insert(light, point).unwrap();
    let sun = boxes.spawn_at(
        Vec3::ZERO,
        Quat::from_rotation_y(0.6) * Quat::from_rotation_x(-0.9),
    );
    let light = crate::DirectionalLight {
        illuminance_lux: 20_000.0,
        ..Default::default()
    };
    boxes.world.insert(sun, light).unwrap();
    boxes.reference_camera();
    boxes
}

/// The pixel `point` lands on.
fn at(image: &Image, point: Vec3) -> [u8; 3] {
    at_in(&view(), image, point)
}

/// The pixel `point` lands on, seen from `view`.
fn at_in(view: &View, image: &Image, point: Vec3) -> [u8; 3] {
    let [x, y] = view
        .project(point, image.width as f32, image.height as f32)
        .expect("in view");
    let i = ((y as u32 * image.width + x as u32) * 4) as usize;
    [image.rgba[i], image.rgba[i + 1], image.rgba[i + 2]]
}

fn luma([r, g, b]: [u8; 3]) -> f32 {
    0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b)
}

const SUITE: &str = "m9_views";

/// The suite's known gaps (`tests/golden/m4_reference/m9_views_gaps.ron`): goldens blessed on
/// Metal that another backend renders differently.
fn gaps() -> known_gap::GateGaps {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/golden/m4_reference/m9_views_gaps.ron"
    );
    known_gap::GateGaps::from_text(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The image against golden `name` in the `m9_views` suite, on the backend under test: within
/// the suite's tolerance, or, for a known gap on this backend, within its record (judged by
/// `known_gap` on the mean FLIP, the p99 still held to the tolerance). `Ok` with a line for the
/// log.
fn check_golden(name: &str, image: &Image) -> Result<String, String> {
    use concordia_testkit::golden::{Golden, GoldenError, RgbaImage};
    let backend = concordia_rhi_select::choose_from_env(Default::default()).unwrap();
    let rgba = RgbaImage::new(image.width, image.height, image.rgba.clone()).unwrap();
    let golden = Golden::from_env();
    let fail = |e: GoldenError| format!("golden {SUITE}/{name} on {backend:?}: {e}");
    let gaps = gaps();
    let bar = gaps.bar("flip_mean")?;
    let Some(gap) = bar.on_backend(backend.as_str()).get(name) else {
        return golden
            .check_on(Some(backend), SUITE, name, &rgba)
            .map(|score| format!("{name}: {:.4} meets the tolerance", score.mean))
            .map_err(fail);
    };
    let tolerance = golden
        .tolerance_on(Some(backend), SUITE, name)
        .map_err(fail)?;
    if bar.limit != tolerance.mean {
        return Err(format!(
            "{name}: the gaps file's limit {} isn't the suite's tolerance {} on {backend:?}",
            bar.limit, tolerance.mean
        ));
    }
    let mean = match golden.check_on(Some(backend), SUITE, name, &rgba) {
        Ok(score) => score.mean,
        Err(GoldenError::Mismatch { score, .. }) if score.p99 <= tolerance.p99 => score.mean,
        Err(e) => return Err(fail(e)),
    };
    known_gap::judge(name, mean, tolerance.mean, Some(gap), gaps.margin)
        .map_err(|e| format!("golden {SUITE}/{name} on {backend:?}: {e}"))
}

const VIEWS: [ViewMode; 6] = [
    ViewMode::surface_cache,
    ViewMode::cards,
    ViewMode::distance_fields,
    ViewMode::screen_gather,
    ViewMode::gi_only,
    ViewMode::radiance_cache,
];

/// Magenta, as the views draw it before tonemapping or after (which lifts green: 208, 95, 208).
fn magenta([r, g, b]: [u8; 3]) -> bool {
    r > 150 && b > 150 && u16::from(g) * 2 < u16::from(r.min(b))
}

#[test]
fn view_modes_render_goldens() {
    let Some(mut r) = photon(GiTier::medium) else {
        return;
    };
    let mut boxes = room();
    let mut lit = None;
    for _ in 0..SETTLE {
        lit = Some(boxes.image(&mut r, view(), ViewMode::lit, SIZE));
    }
    let lit = lit.unwrap();
    let images: Vec<(ViewMode, Image)> = VIEWS
        .into_iter()
        .map(|mode| (mode, boxes.image(&mut r, view(), mode, SIZE)))
        .collect();
    let image = |mode| &images.iter().find(|(m, _)| *m == mode).unwrap().1;
    // The cards: the floor and the box's side are different cards, neither uncovered.
    let (floor, side) = (
        at(image(ViewMode::cards), FLOOR_AT),
        at(image(ViewMode::cards), BOX_FACE_AT),
    );
    assert_ne!(floor, side, "a colour per card");
    let uncovered = [108u8, 108, 108];
    for c in [floor, side] {
        assert!(
            c.iter().zip(uncovered).any(|(a, b)| a.abs_diff(b) > 4),
            "covered by a card: {c:?}"
        );
    }
    // The distance field's normal on the floor points up (as `normals` colours it).
    let [r_, g, b] = at(image(ViewMode::distance_fields), FLOOR_AT);
    assert!(
        g > 240 && (150..215).contains(&r_) && (150..215).contains(&b),
        "the floor's field normal is up: {:?}",
        [r_, g, b]
    );
    // The surface cache holds the lit floor (not magenta, not black).
    let cache = at(image(ViewMode::surface_cache), FLOOR_AT);
    assert!(luma(cache) > 20.0, "the floor's card is lit: {cache:?}");
    assert!(!magenta(cache), "a card covers the floor: {cache:?}");
    // The radiance cache holds light at the floor (M9 9.9c).
    let held = at(image(ViewMode::radiance_cache), FLOOR_AT);
    assert!(
        luma(held) > 5.0,
        "the cache holds the floor's light: {held:?}"
    );
    assert!(!magenta(held), "the cache covers the floor: {held:?}");
    // GI: the floor gathers light; indirect alone is darker than the lit image.
    let gathered = at(image(ViewMode::screen_gather), FLOOR_AT);
    assert!(
        luma(gathered) > 5.0,
        "the floor gathers bounce light: {gathered:?}"
    );
    let indirect = at(image(ViewMode::gi_only), FLOOR_AT);
    assert!(
        luma(indirect) < luma(at(&lit, FLOOR_AT)),
        "indirect alone is darker than direct and indirect: {indirect:?}"
    );
    let failed: Vec<String> = images
        .iter()
        .map(|(mode, image)| check_golden(&format!("{mode:?}"), image))
        .inspect(|verdict| println!("{verdict:?}"))
        .filter_map(Result::err)
        .collect();
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// A floor 200 m across under a glowing ceiling 4 m up, seen from 1.5 m along it: the near floor
/// is in the radiance cache's fine cascade (8 m round the camera), the floor 16 m out only in the
/// coarse one (24 m), and the floor 32 m out in neither.
fn long_floor() -> (Boxes, View) {
    let mut boxes = Boxes::new();
    let grey = boxes.material("grey", 0.6, 0.0);
    let glow = boxes.material("glow", 0.0, 3000.0);
    boxes.block(
        &grey,
        Vec3::new(0.0, -0.1, 0.0),
        Vec3::new(200.0, 0.2, 200.0),
    );
    boxes.block(
        &glow,
        Vec3::new(0.0, 4.1, 0.0),
        Vec3::new(200.0, 0.2, 200.0),
    );
    boxes.reference_camera();
    let view = View {
        eye: Vec3::new(0.0, 1.5, 0.0),
        target: Vec3::new(0.0, 1.0, -10.0),
        projection: Default::default(),
    };
    (boxes, view)
}

const NEAR_FLOOR: Vec3 = Vec3::new(0.0, 0.0, -3.0);
const FAR_FLOOR: Vec3 = Vec3::new(0.0, 0.0, -16.0);
const UNCACHED_FLOOR: Vec3 = Vec3::new(0.0, 0.0, -32.0);

/// Photon plugged in with `settings` (its radiance cache or none).
fn photon_with(settings: super::technique::PhotonSettings) -> Option<Renderer> {
    let device = crate::test_gpu::device()?;
    let mut r = Renderer::new(device, Box::new(crate::test_gpu::compiler())).unwrap();
    r.plug_gi_technique(Box::new(super::technique::PhotonTechnique::new(settings)));
    Some(r)
}

/// The `radiance_cache` view (M9 9.9c) shows the irradiance the cache holds at each surface, the
/// same light under either cascade, its hue saying which: warm in the fine one, cool in the
/// coarse one; magenta where the cache doesn't reach.
#[test]
fn radiance_cache_view_shows_the_light_it_holds_and_each_cascade() {
    let Some(mut r) = photon_with(super::technique::PhotonSettings::fast()) else {
        return;
    };
    let (mut boxes, view) = long_floor();
    let mut image = None;
    for _ in 0..SETTLE {
        image = Some(boxes.image(&mut r, view.clone(), ViewMode::radiance_cache, SIZE));
    }
    let image = image.unwrap();
    let (near, far, beyond) = (
        at_in(&view, &image, NEAR_FLOOR),
        at_in(&view, &image, FAR_FLOOR),
        at_in(&view, &image, UNCACHED_FLOOR),
    );
    for c in [near, far] {
        assert!(luma(c) > 20.0, "the cache holds the ceiling's light: {c:?}");
        assert!(!magenta(c), "the cache covers the floor: {c:?}");
    }
    // The ceiling lights the floor evenly, so the two cascades hold about the same light.
    assert!(
        (luma(near) - luma(far)).abs() < 0.35 * luma(near).max(luma(far)),
        "the same light in each cascade: near {near:?}, far {far:?}"
    );
    assert!(
        i16::from(near[0]) - i16::from(near[2]) > 20,
        "the fine cascade is warm: {near:?}"
    );
    assert!(
        i16::from(far[2]) - i16::from(far[0]) > 20,
        "the coarse cascade is cool: {far:?}"
    );
    assert!(magenta(beyond), "the cache doesn't reach 32 m: {beyond:?}");
}

/// Without the radiance cache, or under probe GI, the `radiance_cache` view is black, as 9.9b's
/// Photon views are under other GI.
#[test]
fn radiance_cache_view_is_black_without_the_cache() {
    let without = super::technique::PhotonSettings {
        radiance: None,
        ..super::technique::PhotonSettings::fast()
    };
    let (Some(mut uncached), Some(mut probes)) = (photon_with(without), photon(GiTier::low)) else {
        return;
    };
    for (name, r) in [("no cache", &mut uncached), ("probes", &mut probes)] {
        let (mut boxes, view) = long_floor();
        let mut image = None;
        for _ in 0..8 {
            image = Some(boxes.image(r, view.clone(), ViewMode::radiance_cache, SIZE));
        }
        let image = image.unwrap();
        for point in [NEAR_FLOOR, FAR_FLOOR, UNCACHED_FLOOR] {
            let c = at_in(&view, &image, point);
            assert!(c.iter().all(|&v| v <= 2), "{name}: black at {point}: {c:?}");
        }
        assert!(
            !r.stats().gi.passes.iter().any(|p| p == "gi.view"),
            "{name}: no view pass: {:?}",
            r.stats().gi.passes
        );
    }
}

/// Renders `frames` frames in perf mode; returns each frame's GI passes, timed passes and timing.
fn timed_frames(
    r: &mut Renderer,
    boxes: &mut Boxes,
    frames: u32,
) -> Vec<(Vec<String>, Vec<String>, GpuTiming)> {
    r.set_perf_mode(true);
    let world = crate::RenderWorld::extract(&boxes.world);
    let request = crate::RenderRequest {
        camera: None,
        view: Some(view()),
        width: SIZE.0,
        height: SIZE.1,
        overlays: None,
        view_mode: ViewMode::lit,
        debug: Vec::new(),
        rigs: Vec::new(),
        ui: Default::default(),
    };
    (0..frames)
        .map(|_| {
            let (tx, rx) = std::sync::mpsc::channel();
            let callbacks = crate::FrameCallbacks {
                presented: None,
                gpu_time: Some(Box::new(move |t| tx.send(t).unwrap())),
            };
            r.render_with(&world, &mut boxes.assets, &request, callbacks)
                .unwrap();
            let timing = rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
            let stats = r.stats();
            (stats.gi.passes.clone(), stats.timed_passes.clone(), timing)
        })
        .collect()
}

#[test]
fn photon_passes_are_each_reported_and_timed() {
    for tier in [GiTier::medium, GiTier::high] {
        let Some(mut r) = photon(tier) else {
            return;
        };
        let mut boxes = room();
        // A clear-coated block, so every reflections lobe has a material that needs it (M7
        // 7.0d: a lobe no drawn material has isn't gathered).
        let coated = boxes.assets.insert_material("coated", coated());
        boxes.block(&coated, Vec3::new(1.5, 0.5, 0.5), Vec3::ONE);
        let frames = timed_frames(&mut r, &mut boxes, 12);
        // High traces reflections; without hardware ray tracing it runs as medium (9.9b), which
        // doesn't (found running M9 on the software path, 9.10a1).
        let reflections = r.stats().gi.tier == Some(GiTier::high);
        let mut expected = vec![
            "gi.sdf",
            "gi.capture",
            "gi.card_light",
            "gi.card_radiosity",
            "gi.gather",
        ];
        if reflections {
            // One reflections gather per lobe (M9 9.7c).
            expected.extend(["gi.reflect", "gi.reflect_second", "gi.reflect_haze"]);
        }
        let reported: std::collections::BTreeSet<&str> = frames
            .iter()
            .flat_map(|(gi, _, _)| gi.iter().map(String::as_str))
            .collect();
        for pass in &expected {
            assert!(
                reported.contains(pass),
                "{tier:?}: {pass} in gi.passes: {reported:?}"
            );
        }
        assert_eq!(
            reported.contains("gi.reflect"),
            reflections,
            "{tier:?} traces reflections only from high: {reported:?}"
        );
        let measured = r.stats().pass_timing == crate::perf::PassTiming::measured;
        // Each frame's GI passes are timed on their own (`render.stats` `passes`).
        for (gi, timed, _) in &frames {
            for pass in gi.iter().filter(|_| measured) {
                assert!(timed.contains(pass), "{pass} is timed: {timed:?}");
            }
        }
        // Per-tier timings, measured and reported (P4), never asserted: the settled frames' mean.
        let settled = &frames[frames.len() / 2..];
        let mut sums: std::collections::BTreeMap<String, f64> = Default::default();
        for (_, timed, timing) in settled {
            for t in crate::perf::pass_times(timed, timing) {
                *sums.entry(t.name).or_default() += t.gpu_ms;
            }
        }
        let n = settled.len() as f64;
        let gi_ms: f64 = sums
            .iter()
            .filter(|(k, _)| k.starts_with("gi."))
            .map(|(_, v)| v / n)
            .sum();
        println!(
            "{tier:?} at {}x{}: gi passes {gi_ms:.3} ms; {:?}",
            SIZE.0,
            SIZE.1,
            sums.iter()
                .filter(|(k, _)| k.starts_with("gi.") || k.starts_with("forward"))
                .map(|(k, v)| format!("{k} {:.3}", v / n))
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn render_stats_report_the_tier_asked_for_and_the_one_that_ran() {
    for tier in [GiTier::low, GiTier::medium, GiTier::high, GiTier::epic] {
        let Some(mut r) = photon(tier) else {
            return;
        };
        let mut boxes = room();
        boxes.image(&mut r, view(), ViewMode::lit, (32, 32));
        let gi = r.stats().gi.clone();
        let caps = r.device().caps().clone();
        let (ran, reason) = super::super::tier_on(tier, &caps);
        assert_eq!(gi.requested_tier, Some(tier));
        assert_eq!(gi.tier, Some(ran), "{gi:?}");
        assert_eq!(gi.tier_reason, reason, "{gi:?}");
        let technique = if ran == GiTier::low {
            "probes"
        } else {
            "photon"
        };
        assert_eq!(gi.technique, technique, "{gi:?}");
        if ran != GiTier::low {
            let hardware = ran >= GiTier::high;
            assert_eq!(
                gi.ray_queries, hardware,
                "{tier:?} traces in hardware: {gi:?}"
            );
        }
        if tier == GiTier::epic {
            assert!(gi.tier_reason.unwrap().contains("hit shading"));
        }
    }
}

/// A clear coat over a grey base (two slabs: the second lobe, and haze under the closure budget).
fn coated() -> concordia_assets::Material {
    use concordia_assets::{Material, MaterialNode, Slab};
    let coat = Slab {
        base_color: [0.0, 0.0, 0.0, 1.0],
        roughness: 0.0,
        transmittance: [1.0; 3],
        ..Slab::default()
    };
    let base = Slab {
        base_color: [0.6, 0.6, 0.6, 1.0],
        roughness: 0.5,
        ..Slab::default()
    };
    Material {
        nodes: [
            ("coat".to_owned(), MaterialNode::Slab(coat)),
            ("base".to_owned(), MaterialNode::Slab(base)),
            (
                "paint".to_owned(),
                MaterialNode::Vertical {
                    top: "coat".to_owned(),
                    bottom: "base".to_owned(),
                },
            ),
        ]
        .into(),
        root: "paint".to_owned(),
        ..Material::default()
    }
}
