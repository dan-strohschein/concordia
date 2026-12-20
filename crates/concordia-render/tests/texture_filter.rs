//! Texture filtering on the GPU (M21 21.81; Unreal's texture Filter, Godot's `texture_filter`): a
//! slot whose filter is `Nearest` reads its nearest texel, so a magnified two-texel image keeps a
//! hard edge; the default filter blends across it. GPU cases skip without a device.

mod common;

use common::{Scene, pixel, renderer};
use concordia_assets::{AlphaMode, TextureData, TextureFilter, TextureFormat};
use concordia_core::math::{Quat, Vec3};
use concordia_render::{Billboard, Camera, Facing, Msaa, Projection, Tonemap};

const SIZE: u32 = 64;

/// A 2 × 1 linear image: red on the left, green on the right.
fn two_texels() -> TextureData {
    TextureData {
        width: 2,
        height: 1,
        format: TextureFormat::Rgba8Linear,
        mips: vec![vec![255, 0, 0, 255, 0, 255, 0, 255]],
    }
}

/// The image on an unlit 2 m billboard filling an orthographic view 2 m high.
fn billboard_scene(filter: TextureFilter) -> Scene {
    let mut s = Scene::new();
    let texture = s.assets.insert_texture("two", two_texels());
    let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    let billboard = Billboard {
        texture: Some(texture),
        size: [2.0, 2.0],
        facing: Facing::Fixed,
        alpha_mode: AlphaMode::Opaque,
        filter,
        ..Billboard::default()
    };
    s.world.insert(id, billboard).unwrap();
    let camera = Camera {
        projection: Projection::Orthographic {
            height: 2.0,
            near: 0.1,
            far: 100.0,
        },
        msaa: Msaa::Off,
        tonemap: Tonemap::Linear,
        exposure_ev100: (1.0f32 / 1.2).log2(),
        ..Camera::reference()
    };
    s.camera(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, camera);
    s
}

/// Just left of the image's middle the default filter mixes in the green texel; nearest shows
/// the red one alone, and the green one just right of the middle.
#[test]
fn a_nearest_slot_reads_its_nearest_texel() {
    let Some(mut r) = renderer() else { return };
    let (left, right, row) = (SIZE / 2 - 3, SIZE / 2 + 2, SIZE / 2);
    let blended = billboard_scene(TextureFilter::Default).render(&mut r, SIZE, SIZE);
    let p = pixel(&blended, left, row);
    assert!(
        p[0] > 100 && p[1] > 100,
        "the default filter blends the texels: {p:?}"
    );
    let nearest = billboard_scene(TextureFilter::Nearest).render(&mut r, SIZE, SIZE);
    let (l, r) = (pixel(&nearest, left, row), pixel(&nearest, right, row));
    assert!(
        l[0] >= 250 && l[1] <= 2 && l[2] <= 2,
        "nearest: the red texel alone: {l:?}"
    );
    assert!(
        r[1] >= 250 && r[0] <= 2 && r[2] <= 2,
        "nearest: the green texel alone: {r:?}"
    );
}
