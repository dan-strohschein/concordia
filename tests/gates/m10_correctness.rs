//! M10 gate item 1 (correctness): over the scripted 300-frame sequence (walkers, characters, the
//! spell arena's 16 moving lights, the glass hall's moving pane and crate), each frame is
//! byte-identical with VSM's page cache on and off, translucent casters included: the oracle
//! M4 4.7b set for opaque casters, held once 10.3 puts translucent casters in the shadow maps.

use concordia_tests::shadow_gate::{
    GateScene, Opened, Settings, gpu, needs, stained_glass_tints_the_floor,
};

/// Frames in the scripted sequence.
const FRAMES: u32 = 300;
/// The frames' size.
const SIZE: (u32, u32) = (256, 144);

/// The first frame of `scene` whose cached and uncached images differ, if any.
fn first_difference(scene: GateScene) -> Option<String> {
    let mut cached = Opened::open(scene, &Settings::default()).unwrap();
    let uncached = Settings {
        cache: false,
        ..Settings::default()
    };
    let mut oracle = Opened::open(scene, &uncached).unwrap();
    for k in 0..FRAMES {
        cached.script(k).unwrap();
        oracle.script(k).unwrap();
        let a = cached.frame(SIZE, None, None).unwrap();
        let b = oracle.frame(SIZE, None, None).unwrap();
        if a.pixels() != b.pixels() {
            let differ = a
                .pixels()
                .chunks(4)
                .zip(b.pixels().chunks(4))
                .filter(|(p, q)| p != q)
                .count();
            return Some(format!(
                "{}: frame {k} differs in {differ} pixels",
                scene.name()
            ));
        }
    }
    None
}

/// Cached frames equal uncached ones over the scripted sequence in the lantern hall, the spell
/// arena and the glass hall, and the glass hall's translucent casters are in the shadow maps.
#[test]
fn m10_cached_frames_equal_uncached_over_the_scripted_sequence() {
    if !gpu() {
        return;
    }
    let mut failed: Vec<String> = [
        GateScene::LanternHall,
        GateScene::SpellArena,
        GateScene::GlassHall,
    ]
    .into_iter()
    .filter_map(first_difference)
    .collect();
    let mut glass = Opened::open(GateScene::GlassHall, &Settings::default()).unwrap();
    let (tinted, note) = stained_glass_tints_the_floor(&mut glass);
    println!("m10 item 1: stained glass on the floor: {note}");
    if !tinted {
        failed.push(needs(
            "10.3",
            &format!("translucent casters don't reach the shadow maps as transmittance yet, so the oracle can't cover them ({note})"),
        ));
    }
    assert!(failed.is_empty(), "{failed:#?}");
}
