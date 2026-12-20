//! Godot shading fidelity on the GPU (M21 21.85), each case printing its measured gap:
//! - Lambert: Godot's `diffuse_lambert` is "not affected by roughness" (Godot's
//!   StandardMaterial3D docs): albedo / π × N·L, plus the GGX highlight. The slab's standard
//!   diffuse shares energy with its specular lobe (× 1 − E_spec(N·V, roughness)); a custom-lit
//!   Lambert slab (`LightModel::default()`, what interchange lowers `IxDiffuse::Lambert` to)
//!   matches the textbook value.
//! - Rim: Godot documents rim's properties, not its curve (it "takes light into account (no
//!   light means no rim)", lights the silhouette, and "rim size depends on roughness"). The
//!   sheen 21.78 mapped it to darkens toward the silhouette when lit from the side; the rim term
//!   per light (`LightModel::rim`, what interchange lowers `IxRim` to) has every property.
//!
//! GPU cases skip without a device.

mod common;

use common::{M1, Scene, linear_pixel, renderer};
use concordia_assets::{Fuzz, LightModel, Material, MaterialNode, Rim, Slab};
use concordia_core::math::{Quat, Vec3};
use concordia_render::{Camera, Image, Msaa, Projection, Renderer, Tonemap};

const PI: f32 = std::f32::consts::PI;
const SIZE: u32 = 64;
const LUX: f32 = 1.5;
const ALBEDO: f32 = 0.8;

/// Exposure 1, displayed linearly, seen orthographically `height` metres tall.
fn ortho(height: f32) -> Camera {
    Camera {
        projection: Projection::Orthographic {
            height,
            near: 0.1,
            far: 50.0,
        },
        msaa: Msaa::Off,
        exposure_ev100: (1.0f32 / 1.2).log2(),
        tonemap: Tonemap::Linear,
        ..Camera::reference()
    }
}

fn matte(roughness: f32) -> Material {
    M1 {
        base_color: [ALBEDO, ALBEDO, ALBEDO, 1.0],
        metallic: 0.0,
        roughness,
        ..M1::default()
    }
    .into()
}

fn with_slab(mut m: Material, edit: impl Fn(&mut Slab)) -> Material {
    for node in m.nodes.values_mut() {
        if let MaterialNode::Slab(s) = node {
            edit(s);
        }
    }
    m
}

/// A floor of `floor` seen from straight above, lit by the sun at N·L = `nol`.
fn floor_lit(floor: Material, nol: f32) -> Scene {
    let mut s = Scene::new();
    let m = s.material("floor", floor);
    s.mesh(
        "cube",
        m,
        Vec3::new(0.0, -0.1, 0.0),
        Quat::IDENTITY,
        Vec3::new(40.0, 0.2, 40.0),
    );
    s.camera(
        Vec3::new(0.0, 10.0, 0.0),
        Vec3::new(0.0, 0.0, -1e-4),
        ortho(8.0),
    );
    let sin = (1.0 - nol * nol).sqrt();
    s.sun(Vec3::new(sin, -nol, 0.0), LUX);
    s
}

/// GGX (Schlick, height-correlated Smith) × N·L of a dielectric of F0 0.04 seen from above with
/// the light at N·L = `nol` (`material.slang`'s `plain_specular`; Godot's default Schlick-GGX).
fn ggx_from_above(nol: f32, roughness: f32) -> f32 {
    let (nov, f0) = (1.0 + 1e-5, 0.04);
    let a = roughness.clamp(0.045, 1.0).powi(2);
    let a2 = a * a;
    // N·H = V·H = cos(θ / 2) with V = N.
    let half = (0.5 + 0.5 * nol).sqrt();
    let f = f0 + (1.0 - f0) * (1.0 - half).powi(5);
    let d = a2 / (PI * (half * half * (a2 - 1.0) + 1.0).powi(2));
    let gv = nol * (nov * nov * (1.0 - a2) + a2).sqrt();
    let gl = nov * (nol * nol * (1.0 - a2) + a2).sqrt();
    f * d * (0.5 / (gv + gl)) * nol
}

/// Godot's Lambert surface: albedo / π × N·L plus the highlight, under `LUX`.
fn godot_lambert(nol: f32, roughness: f32) -> f32 {
    (ALBEDO / PI * nol + ggx_from_above(nol, roughness)) * LUX
}

#[test]
fn a_lambert_slab_is_textbook_lambert_at_every_roughness() {
    let Some(mut r) = renderer() else { return };
    let c = SIZE / 2;
    let mut worst = (0.0f32, 0.0f32);
    for roughness in [0.3, 0.6, 1.0] {
        for nol in [0.8, 0.5] {
            let expected = godot_lambert(nol, roughness);
            let standard = floor_lit(matte(roughness), nol).render(&mut r, SIZE, SIZE);
            let lambert = with_slab(matte(roughness), |s| s.light = Some(LightModel::default()));
            let lambert = floor_lit(lambert, nol).render(&mut r, SIZE, SIZE);
            let st = linear_pixel(&standard, c, c)[0];
            let la = linear_pixel(&lambert, c, c)[0];
            let gap = |v: f32| (v - expected) / expected;
            println!(
                "roughness {roughness} N·L {nol}: Godot Lambert {expected:.4}, standard {st:.4} \
                 ({:+.2}%), Lambert slab {la:.4} ({:+.2}%)",
                gap(st) * 100.0,
                gap(la) * 100.0
            );
            worst = (worst.0.max(gap(st).abs()), worst.1.max(gap(la).abs()));
            assert!(
                gap(la).abs() < 0.02,
                "roughness {roughness} N·L {nol}: Lambert {la} vs Godot {expected}"
            );
        }
    }
    println!(
        "worst gap: standard {:.2}%, Lambert slab {:.2}%",
        worst.0 * 100.0,
        worst.1 * 100.0
    );
}

/// A unit sphere of `material` seen orthographically along −z, lit (when `sun`) from +x.
fn sphere_lit(r: &mut Renderer, material: Material, sun: bool) -> Image {
    let mut s = Scene::new();
    let m = s.material("sphere", material);
    s.mesh("sphere", m, Vec3::ZERO, Quat::IDENTITY, Vec3::splat(2.0));
    s.camera(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO, ortho(2.5));
    if sun {
        s.sun(Vec3::new(-1.0, 0.0, 0.0), LUX);
    }
    s.render(r, SIZE, SIZE)
}

/// The sheen 21.78 mapped Godot's rim to (before 21.85).
fn sheened(roughness: f32) -> Material {
    with_slab(matte(roughness), |s| {
        s.fuzz = Some(Fuzz {
            color: [0.7; 3],
            roughness,
        })
    })
}

/// A plain Lambert slab with (or without) the rim term 21.85 maps Godot's rim to: strength 0.7,
/// white, its power from the roughness (10 × (1 − roughness), at least 1).
fn lambert_rim(roughness: f32, rim: bool) -> Material {
    with_slab(matte(roughness), |s| {
        s.light = Some(LightModel {
            rim: rim.then(|| Rim {
                strength: 0.7,
                power: (10.0 * (1.0 - roughness)).max(1.0),
                tint: 0.0,
            }),
            ..LightModel::default()
        })
    })
}

/// The equator pixel (+x side) where N·V = `nov`, so N·L = √(1 − N·V²).
fn equator(nov: f32) -> u32 {
    let x = (1.0 - nov * nov).sqrt();
    (SIZE as f32 / 2.0 + x * SIZE as f32 / 2.5) as u32
}

/// The rim's share of the lit side: rimmed / plain − 1 at N·V = `nov`.
fn rim_share(plain: &Image, rim: &Image, nov: f32) -> f32 {
    let x = equator(nov);
    let p = linear_pixel(plain, x, SIZE / 2)[0];
    let q = linear_pixel(rim, x, SIZE / 2)[0];
    q / p.max(1e-4) - 1.0
}

/// The share of the rim over the plain surface toward the silhouette, for each roughness.
fn profiles(
    r: &mut Renderer,
    plain: impl Fn(f32) -> Material,
    rim: impl Fn(f32) -> Material,
) -> Vec<Vec<f32>> {
    [0.3, 0.8]
        .iter()
        .map(|&roughness| {
            let p = sphere_lit(r, plain(roughness), true);
            let q = sphere_lit(r, rim(roughness), true);
            [0.9, 0.6, 0.35]
                .iter()
                .map(|&nov| rim_share(&p, &q, nov))
                .collect()
        })
        .collect()
}

#[test]
fn rim_has_godots_documented_properties() {
    let Some(mut r) = renderer() else { return };
    // Before 21.85: the sheen, lit from the side, darkens toward the silhouette (its energy
    // comes out of the base), which Godot's additive rim never does.
    let sheen = profiles(&mut r, matte, sheened);
    println!("sheen (before): share at N·V 0.9, 0.6, 0.35, roughness 0.3 and 0.8 = {sheen:.3?}");
    let rim = profiles(&mut r, |g| lambert_rim(g, false), |g| lambert_rim(g, true));
    println!("rim term (after): share at N·V 0.9, 0.6, 0.35, roughness 0.3 and 0.8 = {rim:.3?}");
    for p in &rim {
        assert!(
            0.0 <= p[0] && p[0] <= p[1] && p[1] <= p[2] && p[2] > p[0] + 0.05,
            "brightest toward the silhouette: {rim:?}"
        );
    }
    assert!(
        rim[1][1] > rim[0][1] + 0.02,
        "a rougher surface has a wider rim: {rim:?}"
    );
    // No light, no rim: with no sun and no environment, the rim adds nothing.
    let dark = sphere_lit(&mut r, lambert_rim(0.5, true), false);
    let edge = linear_pixel(&dark, equator(0.35), SIZE / 2)[0];
    assert!(edge < 0.004, "no light, no rim: {edge}");
}
