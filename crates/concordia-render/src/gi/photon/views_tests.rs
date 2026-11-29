//! GI's tiers, debug views and per-pass stats (M9 9.9b), on a small lit room of boxes: each view
//! mode has a golden plus structural checks, each tier runs what it names, and every Photon pass
//! is reported and timed.

use concordia_core::math::{Quat, Vec3};
use concordia_rhi::GpuTiming;

use super::test_support::Boxes;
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
    boxes
}

/// The pixel `point` lands on.
fn at(image: &Image, point: Vec3) -> [u8; 3] {
    let [x, y] = view()
        .project(point, image.width as f32, image.height as f32)
        .expect("in view");
    let i = ((y as u32 * image.width + x as u32) * 4) as usize;
    [image.rgba[i], image.rgba[i + 1], image.rgba[i + 2]]
}

fn luma([r, g, b]: [u8; 3]) -> f32 {
    0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b)
}

/// The image against golden `name` in the `m9_views` suite, on the backend under test.
fn check_golden(name: &str, image: &Image) -> Result<(), String> {
    let backend = concordia_rhi_select::choose_from_env(Default::default()).unwrap();
    let rgba =
        concordia_testkit::golden::RgbaImage::new(image.width, image.height, image.rgba.clone())
            .unwrap();
    concordia_testkit::golden::Golden::from_env()
        .check_on(Some(backend), "m9_views", name, &rgba)
        .map(|_| ())
        .map_err(|e| format!("golden m9_views/{name} on {backend:?}: {e}"))
}

const VIEWS: [ViewMode; 5] = [
    ViewMode::surface_cache,
    ViewMode::cards,
    ViewMode::distance_fields,
    ViewMode::screen_gather,
    ViewMode::gi_only,
];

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
    assert!(
        !(cache[0] > 200 && cache[1] < 40 && cache[2] > 200),
        "a card covers the floor: {cache:?}"
    );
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
        .filter_map(|(mode, image)| check_golden(&format!("{mode:?}"), image).err())
        .collect();
    assert!(failed.is_empty(), "{}", failed.join("\n"));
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
    for (tier, reflections) in [(GiTier::medium, false), (GiTier::high, true)] {
        let Some(mut r) = photon(tier) else {
            return;
        };
        let mut boxes = room();
        let frames = timed_frames(&mut r, &mut boxes, 12);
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
        let (ran, reason) = tier.on(&caps);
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
