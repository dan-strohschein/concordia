//! Multiple-scattering energy compensation (M21 21.130): a rough metal keeps the light its
//! microfacets bounce more than once (Turquin 2019; Kulla & Conty 2017), as Godot's does.

use std::f32::consts::PI;

use concordia_assets::{Material, MaterialNode, Slab};
use concordia_core::math::Vec3;
use concordia_material::MaterialProgram;
use concordia_material::sampling::{hammersley, importance_ggx};

/// ∫ f(v, l) dω over light directions, by GGX importance sampling of `slab`'s own lobe.
fn furnace(slab: &Slab, view_cos: f32) -> Vec3 {
    let program = MaterialProgram::compile(&one(slab.clone())).unwrap();
    let v = Vec3::new((1.0 - view_cos * view_cos).max(0.0).sqrt(), 0.0, view_cos);
    let r = slab.roughness.clamp(0.045, 1.0);
    let a = r * r;
    let n = 16_384;
    let mut sum = Vec3::ZERO;
    for i in 0..n {
        let h = importance_ggx(hammersley(i, n), Vec3::Z, a);
        let l = 2.0 * v.dot(h) * h - v;
        let (noh, voh) = (h.z.max(1e-6), v.dot(h).max(1e-6));
        if l.z <= 0.0 {
            continue;
        }
        let a2 = a * a;
        let f = noh * noh * (a2 - 1.0) + 1.0;
        let pdf = a2 / (PI * f * f) * noh / (4.0 * voh);
        sum += program.eval(Vec3::Z, v, l).color / pdf;
    }
    sum / n as f32
}

fn one(slab: Slab) -> Material {
    Material {
        nodes: [("s".to_owned(), MaterialNode::Slab(slab))].into(),
        root: "s".to_owned(),
        ..Material::default()
    }
}

fn metal(albedo: f32, roughness: f32) -> Slab {
    Slab {
        base_color: [albedo, albedo, albedo, 1.0],
        metallic: 1.0,
        roughness,
        ..Slab::default()
    }
}

#[test]
fn a_white_metal_reflects_everything_at_every_roughness() {
    for roughness in [0.2, 0.6, 1.0] {
        for view_cos in [0.3, 0.7, 1.0] {
            let e = furnace(&metal(1.0, roughness), view_cos).x;
            assert!(
                (0.98..=1.02).contains(&e),
                "white metal at roughness {roughness}, cos {view_cos} reflects {e}"
            );
        }
    }
}

/// Godot 4.6.3, metallic 1, roughness 1, head-on: (albedo, white sky alone, sun alone).
const GODOT: [(f32, f32, f32); 4] = [
    (0.25, 0.1208, 0.0970),
    (0.50, 0.3274, 0.2629),
    (0.75, 0.6201, 0.4981),
    (1.00, 0.9990, 0.8023),
];

#[test]
fn a_rough_metal_in_white_sky_matches_godot() {
    for (albedo, sky, _) in GODOT {
        let e = furnace(&metal(albedo, 1.0), 1.0).x;
        assert!(
            (e / sky - 1.0).abs() <= 0.02,
            "albedo {albedo}: sky reflects {e}, Godot {sky}"
        );
    }
}

#[test]
fn a_rough_metal_under_the_sun_scales_with_albedo_as_godot() {
    let sun = |albedo: f32| {
        let p = MaterialProgram::compile(&one(metal(albedo, 1.0))).unwrap();
        p.eval(Vec3::Z, Vec3::Z, Vec3::Z).color.x
    };
    let white = sun(1.0);
    for (albedo, _, godot) in GODOT {
        let (ours, theirs) = (sun(albedo) / white, godot / GODOT[3].2);
        assert!(
            (ours / theirs - 1.0).abs() <= 0.02,
            "albedo {albedo}: sun ratio {ours}, Godot {theirs}"
        );
    }
}
