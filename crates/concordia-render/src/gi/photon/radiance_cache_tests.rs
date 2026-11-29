//! Photon's radiance cache (M9 9.6c): long gather rays end in M4's probe volume instead of
//! tracing on, without losing light and with less noise; in a long dark hall lit by a glowing
//! panel at its far end.

use concordia_core::math::Vec3;

use super::radiance_cache::CacheSettings;
use super::technique::{PhotonSettings, PhotonTechnique};
use super::technique_tests::{RHO, gathered_centre, room};
use super::test_support::Boxes;
use crate::Renderer;

/// Photon with the radiance cache (`Some`) or tracing every ray on (`None`).
fn photon(radiance: Option<CacheSettings>) -> Option<Renderer> {
    let device = crate::test_gpu::device()?;
    let mut r = Renderer::new(device, Box::new(crate::test_gpu::compiler())).unwrap();
    let settings = PhotonSettings {
        radiance,
        ..PhotonSettings::fast()
    };
    r.plug_gi_technique(Box::new(PhotonTechnique::new(settings)));
    Some(r)
}

/// A dark hall 10 m long, a glowing panel filling its far end; `frames` frames looking down at the
/// floor 7 m from the panel, so every ray that reaches it travels past the cache's reach.
fn hall(r: &mut Renderer, frames: u32) {
    let mut boxes = Boxes::new();
    let walls = boxes.material("wall", RHO, 0.0);
    let glow = boxes.material("glow", 0.0, 30.0);
    room(
        &mut boxes,
        &walls,
        Vec3::new(-5.0, 0.0, -1.5),
        Vec3::new(5.0, 3.0, 1.5),
    );
    boxes.block(&glow, Vec3::new(4.9, 1.5, 0.0), Vec3::new(0.2, 3.0, 3.0));
    for _ in 0..frames {
        boxes.frame(r, Vec3::new(-3.0, 2.0, 0.0), Vec3::new(-2.0, 0.0, 0.0));
    }
}

/// How much neighbouring texels of the gather differ, relative to its mean (its noise).
fn grain(r: &mut Renderer) -> f32 {
    let (texels, (w, h)) = r.read_screen_gi().expect("Photon gathered this frame");
    let (mut step, mut sum) = (0.0, 0.0);
    for y in h / 4..3 * h / 4 {
        for x in w / 4..3 * w / 4 {
            let (a, b) = (
                texels[(y * w + x) as usize][1],
                texels[(y * w + x + 1) as usize][1],
            );
            step += (a - b).abs();
            sum += a;
        }
    }
    step / sum.max(1e-6)
}

/// The hall's floor irradiance (lux) under the view's middle: a radiosity solution of the hall
/// (25 cm patches, every bounce; 1.05 of it straight from the panel).
const HALL_FLOOR_LUX: f32 = 3.35;

#[test]
fn long_rays_end_in_the_radiance_cache_without_losing_light() {
    let Some(mut cached) = photon(Some(CacheSettings::default())) else {
        return;
    };
    hall(&mut cached, 60);
    let gathered = gathered_centre(&mut cached, 0.5);
    assert!(
        (gathered - HALL_FLOOR_LUX).abs() <= 0.2 * HALL_FLOOR_LUX,
        "with the cache {gathered}, the hall's radiosity {HALL_FLOOR_LUX}"
    );
}

#[test]
fn the_radiance_cache_lowers_the_gathers_noise() {
    let (Some(mut traced), Some(mut cached)) =
        (photon(None), photon(Some(CacheSettings::default())))
    else {
        return;
    };
    // Long enough for the cards to be lit, short enough that the blend hasn't averaged the noise.
    hall(&mut traced, 6);
    hall(&mut cached, 6);
    let (raw, smooth) = (grain(&mut traced), grain(&mut cached));
    assert!(raw > 0.0, "the floor is lit");
    assert!(
        smooth < 0.7 * raw,
        "with the cache {smooth}, tracing on {raw}"
    );
}
