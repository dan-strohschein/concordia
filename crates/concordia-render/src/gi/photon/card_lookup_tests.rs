//! Hit lighting's card lookup (M7 7.0d): a hit finds its cards through a hierarchy over the
//! instances' bounds, so the lookup's work grows with the logarithm of the instance count, not
//! with the count (M9 9.4b looped over every instance for every hit).

use concordia_core::math::{Quat, Vec3};
use concordia_rhi::{Command, CommandList, transfer};

use super::card_light::CardLightSettings;
use super::test_support::{Boxes, renderer};
use super::tracer::TraceScene;
use crate::DirectionalLight;

/// `card_cache.slang`'s `NO_CARD`.
const NO_CARD: u32 = u32::MAX;

/// A lit floor and box in view, and `extra` small boxes far behind the camera.
fn scene(extra: usize) -> Boxes {
    let mut boxes = Boxes::new();
    let grey = boxes.material("grey", 0.6, 0.0);
    boxes.block(&grey, Vec3::new(0.0, -0.1, 0.0), Vec3::new(8.0, 0.2, 8.0));
    boxes.block(&grey, Vec3::new(1.0, 0.5, -1.0), Vec3::splat(1.0));
    for i in 0..extra {
        let at = Vec3::new(
            -20.0 + (i % 40) as f32,
            0.25 + (i / 40 % 5) as f32,
            30.0 + (i / 200) as f32 * 2.0,
        );
        boxes.block(&grey, at, Vec3::splat(0.5));
    }
    let sun = boxes.spawn_at(
        Vec3::ZERO,
        Quat::from_rotation_arc(Vec3::NEG_Z, Vec3::new(-0.3, -1.0, -0.4).normalize()),
    );
    let light = DirectionalLight {
        illuminance_lux: 10_000.0,
        ..DirectionalLight::default()
    };
    boxes.world.insert(sun, light).unwrap();
    boxes
}

/// Points on the floor and the box's faces in view, each with its normal.
fn probes() -> Vec<(Vec3, Vec3)> {
    let mut out: Vec<(Vec3, Vec3)> = (0..16)
        .map(|i| {
            let p = Vec3::new(-3.0 + 0.4 * (i % 4) as f32, 0.0, 0.5 + 0.5 * (i / 4) as f32);
            (p, Vec3::Y)
        })
        .collect();
    out.push((Vec3::new(1.0, 1.0, -1.0), Vec3::Y));
    out.push((Vec3::new(1.0, 0.5, -0.5), Vec3::Z));
    out.push((Vec3::new(0.5, 0.5, -1.0), Vec3::NEG_X));
    out
}

/// `card_find_counted` at each probe with `slack`: (card, hierarchy nodes visited).
fn find(
    r: &mut crate::Renderer,
    points: &[(Vec3, Vec3)],
    slack: f32,
) -> (TraceScene, Vec<(u32, u32)>) {
    let (scene, words) = probe::<2>(r, "card_probe", points, slack);
    (scene, words.into_iter().map(|[a, b]| (a, b)).collect())
}

/// What `card_check.slang`'s `entry` writes at each of `points` (with its normal): `N` words.
pub(super) fn probe<const N: usize>(
    r: &mut crate::Renderer,
    entry: &str,
    points: &[(Vec3, Vec3)],
    slack: f32,
) -> (TraceScene, Vec<[u32; N]>) {
    let device = r.device().clone();
    let scene = r
        .surface_cache()
        .expect("the technique's cache")
        .trace_scene()
        .expect("lit this frame");
    let rows: Vec<u8> = points
        .iter()
        .flat_map(|(p, n)| [p.extend(slack).to_array(), n.extend(0.0).to_array()])
        .flatten()
        .flat_map(f32::to_le_bytes)
        .collect();
    let device = device.as_ref();
    let input = transfer::upload(device, &rows, "card probes").unwrap();
    let size = (points.len() * N * 4) as u64;
    let out = transfer::storage_buffer(device, size, "card finds").unwrap();
    let index = |b| device.buffer_index(b).unwrap().0;
    let push = [
        scene.cards,
        scene.instances,
        scene.instance_count,
        scene.normal,
        scene.radiance,
        index(input),
        index(out),
        points.len() as u32,
    ];
    let mut list = CommandList::new("card probe");
    list.push(Command::SetPipeline(crate::test_gpu::compute(
        device,
        "card_check.slang",
        entry,
    )));
    list.push(Command::PushConstants(
        push.iter().flat_map(|w| w.to_le_bytes()).collect(),
    ));
    list.push(Command::Dispatch {
        groups: [(points.len() as u32).div_ceil(64), 1, 1],
    });
    transfer::submit_and_wait(device, &list).unwrap();
    let raw = transfer::download(device, out, size).unwrap();
    device.destroy_buffer(input);
    device.destroy_buffer(out);
    let words: Vec<u32> = raw
        .chunks(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    (scene, words.as_chunks::<N>().0.to_vec())
}

/// The scene with `extra` far boxes settled; the probes' finds.
fn settled(extra: usize) -> Option<(TraceScene, Vec<(u32, u32)>)> {
    let mut r = renderer(CardLightSettings {
        rays: 0,
        budget: u64::MAX,
        ..CardLightSettings::default()
    })?;
    let mut boxes = scene(extra);
    for _ in 0..4 {
        boxes.frame(&mut r, Vec3::new(0.0, 2.0, 4.0), Vec3::ZERO);
    }
    Some(find(&mut r, &probes(), 0.1))
}

#[test]
fn card_lookup_visits_grow_logarithmically_with_instances() {
    let Some((few, small)) = settled(8) else {
        return;
    };
    let (many, large) = settled(1000).unwrap();
    assert!(
        many.instance_count >= 500,
        "most far boxes are in the card table (the atlas fills first): {} instances",
        many.instance_count
    );
    for (i, ((a, _), (b, _))) in small.iter().zip(&large).enumerate() {
        assert_ne!(
            *a, NO_CARD,
            "probe {i} finds a card among {} instances",
            few.instance_count
        );
        assert_ne!(
            *b, NO_CARD,
            "probe {i} finds a card among {} instances",
            many.instance_count
        );
    }
    let most = |finds: &[(u32, u32)]| finds.iter().map(|(_, v)| *v).max().unwrap();
    let (few_visits, many_visits) = (most(&small), most(&large));
    println!(
        "nodes visited, most of any probe: {few_visits} of {} instances, {many_visits} of {}",
        few.instance_count, many.instance_count
    );
    // A balanced walk to a point visits about two nodes a level; the loop it replaced tested
    // every instance's bounds.
    let levels = (many.instance_count as f32).log2().ceil() as u32;
    assert!(
        many_visits <= 4 * levels,
        "{many_visits} nodes visited among {} instances (at most {} for a logarithmic walk)",
        many.instance_count,
        4 * levels
    );
}

/// A glowing panel close in front of a dark wall faces as the wall does: a hit on the panel sees
/// the panel, and one on the wall beside it the wall, whichever came first.
#[test]
fn a_hit_sees_the_nearest_of_surfaces_facing_alike() {
    const GLOW: f32 = 30.0;
    for panel_first in [false, true] {
        let Some(mut r) = renderer(CardLightSettings {
            rays: 0,
            budget: u64::MAX,
            ..CardLightSettings::default()
        }) else {
            return;
        };
        let mut boxes = Boxes::new();
        let dark = boxes.material("dark", 0.5, 0.0);
        let glow = boxes.material("glow", 0.0, GLOW);
        let wall = (&dark, Vec3::new(0.0, 1.5, -0.1), Vec3::new(4.0, 3.0, 0.2));
        let panel = (&glow, Vec3::new(0.5, 1.5, 0.1), Vec3::new(1.0, 1.0, 0.2));
        let order = if panel_first {
            [panel, wall]
        } else {
            [wall, panel]
        };
        for (material, at, size) in order {
            boxes.block(material, at, size);
        }
        for _ in 0..4 {
            boxes.frame(&mut r, Vec3::new(0.0, 1.5, 4.0), Vec3::new(0.0, 1.5, 0.0));
        }
        let points = [
            (Vec3::new(0.5, 1.5, 0.2), Vec3::Z),
            (Vec3::new(-1.0, 1.5, 0.0), Vec3::Z),
        ];
        let (_, light) = probe::<4>(&mut r, "card_light_probe", &points, 0.25);
        let [on_panel, on_wall] = [light[0], light[1]].map(|l| f32::from_bits(l[1]));
        assert!(
            (on_panel - GLOW).abs() < 0.01 * GLOW && on_wall == 0.0,
            "panel first {panel_first}: {on_panel} on the panel, {on_wall} on the wall"
        );
    }
}
