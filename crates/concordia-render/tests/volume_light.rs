//! Photon in the volume (M9 9.8b1): a froxel lighting volume, fed from GI's radiance cache, lights
//! what the screen's gather can't: fog (its in-scattered bounce light) and translucent surfaces
//! (their indirect diffuse light). Here: when its pass runs. Its light against the path tracer is
//! `concordia-tests`' `volume_light` (judged with the known gaps). GPU cases skip without a device
//! unless one is required.

mod common;

use common::{Scene, renderer};
use concordia_assets::{AlphaMode, Material, MaterialNode, Slab};
use concordia_core::math::{Quat, Vec3};
use concordia_render::gi::{Gi, GiTechnique};
use concordia_render::{Camera, Fog, Msaa, PointLight, Projection, Renderer, Tonemap};

const SIZE: u32 = 64;
/// The camera, near the room's +Z end, looking down its length at the black far wall.
const EYE: Vec3 = Vec3::new(0.0, 1.5, 3.4);
const TARGET: Vec3 = Vec3::new(0.0, 1.5, -4.0);
/// The room's inside: 6 m across, 3 m high, 8 m long.
const LO: Vec3 = Vec3::new(-3.0, 0.0, -4.0);
const HI: Vec3 = Vec3::new(3.0, 3.0, 4.0);
const WALL: f32 = 0.2;

/// A rough diffuse slab with no specular lobe: only diffuse light, which the volume holds, shows
/// (reflections are 9.7d's).
fn diffuse(albedo: f32, alpha: f32) -> Material {
    let slab = Slab {
        base_color: [albedo, albedo, albedo, alpha],
        roughness: 1.0,
        metallic: 0.0,
        specular: 0.0,
        ..Slab::default()
    };
    Material {
        nodes: [("s".to_owned(), MaterialNode::Slab(slab))].into(),
        root: "s".to_owned(),
        alpha_mode: if alpha < 1.0 {
            AlphaMode::Blend
        } else {
            AlphaMode::Opaque
        },
        ..Material::default()
    }
}

/// The room: grey walls, floor and ceiling, a black far wall (−Z), a point light under the
/// ceiling, and the camera.
fn room() -> Scene {
    let mut s = Scene::new();
    let grey = s.material("grey", diffuse(0.6, 1.0));
    let black = s.material("black", diffuse(0.0, 1.0));
    let (c, size) = ((LO + HI) / 2.0, HI - LO + Vec3::splat(2.0 * WALL));
    for axis in 0..3 {
        for positive in [false, true] {
            let mut at = c;
            at[axis] = if positive {
                HI[axis] + WALL / 2.0
            } else {
                LO[axis] - WALL / 2.0
            };
            let mut scale = size;
            scale[axis] = WALL;
            let face = if axis == 2 && !positive {
                black.clone()
            } else {
                grey.clone()
            };
            s.mesh("cube", face, at, Quat::IDENTITY, scale);
        }
    }
    let lamp = s.entity(Vec3::new(0.0, 2.6, 1.0), Quat::IDENTITY, Vec3::ONE);
    s.world
        .insert(
            lamp,
            PointLight {
                intensity_lumens: 150.0,
                range: 20.0,
                ..Default::default()
            },
        )
        .unwrap();
    s.camera(
        EYE,
        TARGET,
        Camera {
            projection: Projection::Perspective {
                fov_y: 0.9,
                near: 0.1,
                far: 100.0,
            },
            msaa: Msaa::Off,
            // Exposure 1: exposed radiance is radiance, displayed linearly.
            exposure_ev100: (1.0f32 / 1.2).log2(),
            tonemap: Tonemap::Linear,
            ..Camera::reference()
        },
    );
    s
}

/// The room in homogeneous fog.
fn foggy_room() -> Scene {
    let mut s = room();
    let id = s.world.spawn(&mut s.ids).unwrap();
    s.world
        .insert(
            id,
            Fog {
                density: 0.15,
                albedo: [0.9; 3],
                anisotropy: 0.3,
                ..Fog::default()
            },
        )
        .unwrap();
    s
}

/// The room with a translucent panel (`ALPHA`, albedo 0.8) standing across it, facing the camera,
/// in front of the black far wall.
const ALPHA: f32 = 0.6;
const PANEL: Vec3 = Vec3::new(0.0, 1.5, -1.5);
fn panel_room() -> Scene {
    let mut s = room();
    let glass = s.material("panel", diffuse(0.8, ALPHA));
    s.mesh(
        "plane",
        glass,
        PANEL,
        Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
        Vec3::splat(1.6),
    );
    s
}

/// GI `technique` at the device's default tier.
fn gi(technique: GiTechnique) -> Gi {
    Gi {
        technique,
        ..Gi::default()
    }
}

/// The volume's pass runs only where it has a source and something to light: GI with a radiance
/// cache (Photon's, or probe GI's probes) and fog or a translucent surface. With GI off it doesn't
/// run and fog and translucent surfaces look as they did (direct light and the environment).
#[test]
fn the_lighting_volume_runs_only_with_gi_and_something_to_light() {
    let Some(mut r) = renderer() else {
        return;
    };
    let runs = |r: &Renderer| r.stats().passes.iter().any(|n| n == "volume.light");
    for (mut s, what) in [(foggy_room(), "fog"), (panel_room(), "a translucent panel")] {
        r.set_gi(gi(GiTechnique::off)).unwrap();
        s.render(&mut r, SIZE, SIZE);
        assert!(!runs(&r), "GI off, {what}: no volume pass");
        for technique in [GiTechnique::photon, GiTechnique::probes] {
            r.set_gi(gi(technique)).unwrap();
            s.render(&mut r, SIZE, SIZE);
            assert!(runs(&r), "{technique:?}, {what}: {:?}", r.stats().passes);
        }
    }
    let mut plain = room();
    r.set_gi(gi(GiTechnique::photon)).unwrap();
    plain.render(&mut r, SIZE, SIZE);
    assert!(!runs(&r), "nothing to light: no volume pass");
}
