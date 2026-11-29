//! Photon's reflections (M9 9.7a): a mirror floor's traced reflection against the scene's exact
//! mirror image: a glowing box where the mirrored view ray meets it, the sky where it doesn't.

use concordia_assets::{Material, MaterialNode, Slab};
use concordia_core::math::{Mat4, Vec3, Vec4};
use concordia_render_types::view_matrix;

use super::technique::{PhotonSettings, PhotonTechnique};
use super::test_support::Boxes;
use crate::{Projection, Renderer, View};

pub(super) const SIZE: u32 = 64;
pub(super) const EYE: Vec3 = Vec3::new(0.0, 1.2, 3.5);
pub(super) const TARGET: Vec3 = Vec3::new(0.0, 0.0, 0.0);
pub(super) const GLOW: f32 = 5.0;
pub(super) const GLOW_BOX: (Vec3, Vec3) = (Vec3::new(-0.4, 0.4, -1.2), Vec3::new(1.2, 0.8, 0.6));
/// A uniform sky of this radiance.
pub(super) const SKY: f32 = 0.5;

pub(super) fn sky() -> [Vec3; 9] {
    let mut sh = [Vec3::ZERO; 9];
    sh[0] = Vec3::splat(SKY * std::f32::consts::PI / 0.282_095);
    sh
}

/// Where the ray from `o` along `d` enters the box `(centre, size)` grown by `grow`.
pub(super) fn hit_box(o: Vec3, d: Vec3, (c, s): (Vec3, Vec3), grow: f32) -> Option<f32> {
    let (lo, hi) = (
        c - s / 2.0 - Vec3::splat(grow),
        c + s / 2.0 + Vec3::splat(grow),
    );
    let inv = d.recip();
    let (a, b) = ((lo - o) * inv, (hi - o) * inv);
    let (near, far) = (a.min(b).max_element(), a.max(b).min_element());
    (near <= far && far > 0.0).then_some(near.max(0.0))
}

pub(super) fn view_proj() -> Mat4 {
    let view = View {
        eye: EYE,
        target: TARGET,
        projection: Projection::default(),
    };
    view.projection.matrix(1.0).unwrap() * view_matrix(&view.world_matrix().unwrap())
}

/// What the floor (y = 0) at a half-resolution pixel sees along its exact mirror ray.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Seen {
    /// Clearly the glowing box.
    Glow,
    /// Clearly the sky.
    Sky,
}

/// The floor point a half-resolution pixel stands for (its top-left full-resolution texel), or
/// `None` off the floor, on the box or near the floor's edge.
pub(super) fn floor_point(x: u32, y: u32) -> Option<Vec3> {
    let ndc = Vec4::new(
        (2.0 * x as f32 + 0.5) / SIZE as f32 * 2.0 - 1.0,
        1.0 - (2.0 * y as f32 + 0.5) / SIZE as f32 * 2.0,
        1.0,
        1.0,
    );
    let near = view_proj().inverse() * ndc;
    let dir = (near.truncate() / near.w - EYE).normalize();
    if dir.y >= -0.01 || hit_box(EYE, dir, GLOW_BOX, 0.0).is_some() {
        return None;
    }
    let p = EYE + dir * (-EYE.y / dir.y);
    (p.x.abs() <= 4.5 && p.z.abs() <= 4.5).then_some(p)
}

/// What half-resolution pixel (`x`, `y`) of the floor clearly sees in its mirror (`None`: off
/// the floor, or by the box's outline).
pub(super) fn seen(x: u32, y: u32) -> Option<Seen> {
    let p = floor_point(x, y)?;
    let m = (p - EYE).normalize() * Vec3::new(1.0, -1.0, 1.0);
    match (
        hit_box(p, m, GLOW_BOX, -0.08),
        hit_box(p, m, GLOW_BOX, 0.08),
    ) {
        (Some(_), Some(_)) => Some(Seen::Glow),
        (None, None) => Some(Seen::Sky),
        _ => None,
    }
}

#[test]
fn mirror_reflection_shows_the_scene_and_the_sky() {
    let Some(device) = crate::test_gpu::device() else {
        return;
    };
    let mut r = Renderer::new(device, Box::new(crate::test_gpu::compiler())).unwrap();
    r.plug_gi_technique(Box::new(PhotonTechnique::with_sky(
        PhotonSettings::fast(),
        sky(),
    )));
    let mut boxes = Boxes::new();
    let mirror = Slab {
        base_color: [1.0; 4],
        metallic: 1.0,
        roughness: 0.0,
        ..Slab::default()
    };
    let mirror = boxes.assets.insert_material(
        "mirror",
        Material {
            nodes: [("s".to_owned(), MaterialNode::Slab(mirror))].into(),
            root: "s".to_owned(),
            ..Material::default()
        },
    );
    let glow = boxes.material("glow", 0.0, GLOW);
    boxes.block(
        &mirror,
        Vec3::new(0.0, -0.1, 0.0),
        Vec3::new(10.0, 0.2, 10.0),
    );
    boxes.block(&glow, GLOW_BOX.0, GLOW_BOX.1);
    for _ in 0..12 {
        boxes.frame(&mut r, EYE, TARGET);
    }
    let (texels, (w, h)) = r
        .read_screen_reflection(super::gather::ReflectionLobe::First)
        .expect("Photon traced reflections");
    let (mut boxed, mut skied) = (0, 0);
    for y in 0..h {
        for x in 0..w {
            let got = texels[(y * w + x) as usize];
            match seen(x, y) {
                Some(Seen::Glow) => {
                    assert!(
                        (got[1] - GLOW).abs() <= 0.1 * GLOW,
                        "pixel {x},{y}: the box's {GLOW}, got {got:?}"
                    );
                    boxed += 1;
                }
                Some(Seen::Sky) => {
                    assert!(
                        (got[1] - SKY).abs() <= 0.1 * SKY,
                        "pixel {x},{y}: the sky's {SKY}, got {got:?}"
                    );
                    skied += 1;
                }
                None => {}
            }
        }
    }
    assert!(
        boxed > 20 && skied > 50,
        "{boxed} pixels reflect the box, {skied} the sky"
    );
}
