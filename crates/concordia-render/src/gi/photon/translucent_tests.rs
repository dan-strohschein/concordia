//! Translucent surfaces under Photon (M9 9.8a1): the gather is made from the prepass, which holds
//! only opaque surfaces, so a blended surface must not read the gathered light of the surface
//! behind it. Until 9.8b's lighting volume it takes no screen GI (the environment still lights it).

use concordia_assets::{AlphaMode, AssetRef, Material, MaterialNode, Slab};
use concordia_core::math::{Quat, Vec3};

use super::technique::{PhotonSettings, PhotonTechnique};
use super::test_support::Boxes;
use crate::{Camera, Image, RenderRequest, RenderWorld, Renderer, Tonemap};

const SIZE: u32 = 64;
const EYE: Vec3 = Vec3::new(1.0, 2.6, 1.2);
/// The panel's centre, at the middle of the view.
const PANEL: Vec3 = Vec3::new(1.0, 0.8, 0.0);

fn photon() -> Option<Renderer> {
    let device = crate::test_gpu::device()?;
    let mut r = Renderer::new(device, Box::new(crate::test_gpu::compiler())).unwrap();
    r.plug_gi_technique(Box::new(PhotonTechnique::new(PhotonSettings::fast())));
    Some(r)
}

/// A rough slab of `albedo`, blended or opaque.
fn panel_material(boxes: &mut Boxes, blend: bool) -> AssetRef {
    let slab = Slab {
        base_color: [0.8, 0.8, 0.8, 1.0],
        roughness: 1.0,
        ..Slab::default()
    };
    boxes.assets.insert_material(
        "panel",
        Material {
            nodes: [("s".to_owned(), MaterialNode::Slab(slab))].into(),
            root: "s".to_owned(),
            alpha_mode: if blend {
                AlphaMode::Blend
            } else {
                AlphaMode::Opaque
            },
            ..Material::default()
        },
    )
}

/// A dark room lit by a glowing box, a panel (blended or opaque) over the floor beside the box,
/// and a camera looking down at the panel; the panel's mean green after 40 frames.
fn panel_brightness(blend: bool) -> Option<f32> {
    let mut r = photon()?;
    let mut boxes = Boxes::new();
    let walls = boxes.material("wall", 0.5, 0.0);
    let glow = boxes.material("glow", 0.0, 20.0);
    for (at, size) in [
        (Vec3::new(0.0, -0.1, 0.0), Vec3::new(4.4, 0.2, 4.4)),
        (Vec3::new(0.0, 3.1, 0.0), Vec3::new(4.4, 0.2, 4.4)),
        (Vec3::new(-2.1, 1.5, 0.0), Vec3::new(0.2, 3.0, 4.4)),
        (Vec3::new(2.1, 1.5, 0.0), Vec3::new(0.2, 3.0, 4.4)),
        (Vec3::new(0.0, 1.5, -2.1), Vec3::new(4.4, 3.0, 0.2)),
        (Vec3::new(0.0, 1.5, 2.1), Vec3::new(4.4, 3.0, 0.2)),
    ] {
        boxes.block(&walls, at, size);
    }
    boxes.block(&glow, Vec3::new(0.0, 0.25, 0.0), Vec3::new(0.6, 0.5, 0.6));
    let panel = panel_material(&mut boxes, blend);
    boxes.block(&panel, PANEL, Vec3::new(1.0, 0.02, 1.0));
    let look = Quat::from_rotation_arc(Vec3::NEG_Z, (PANEL - EYE).normalize());
    let camera = boxes.spawn_at(EYE, look);
    let lens = Camera {
        exposure_ev100: (1.0f32 / 1.2).log2(),
        tonemap: Tonemap::Linear,
        ..Camera::reference()
    };
    boxes.world.insert(camera, lens).unwrap();
    let mut image = None;
    for _ in 0..40 {
        image = Some(shot(&mut r, &mut boxes));
    }
    let image = image.unwrap();
    let mut sum = 0.0;
    for y in SIZE / 2 - 4..SIZE / 2 + 4 {
        for x in SIZE / 2 - 4..SIZE / 2 + 4 {
            sum += f32::from(image.rgba[((y * SIZE + x) * 4 + 1) as usize]);
        }
    }
    Some(sum / 64.0)
}

fn shot(r: &mut Renderer, boxes: &mut Boxes) -> Image {
    let request = RenderRequest {
        camera: None,
        view: None,
        width: SIZE,
        height: SIZE,
        overlays: None,
        view_mode: crate::ViewMode::default(),
        debug: Vec::new(),
        rigs: Vec::new(),
        ui: Default::default(),
    };
    let world = RenderWorld::extract(&boxes.world);
    r.render(&world, &mut boxes.assets, &request).unwrap()
}

/// The floor under the panel gathers the glowing box's light; the panel's top, facing away from
/// the box, gathers little. A blended panel (alpha 1) must not show the floor's light: it is no
/// brighter than the same panel opaque, which gathers its own.
#[test]
fn translucent_surfaces_skip_the_gather_of_what_is_behind_them() {
    let Some(opaque) = panel_brightness(false) else {
        return;
    };
    let blended = panel_brightness(true).unwrap();
    eprintln!("the panel's green: opaque {opaque}, blended {blended}");
    assert!(
        opaque > 5.0,
        "the opaque panel gathers some light: {opaque}"
    );
    assert!(
        blended <= opaque + 2.0,
        "the blended panel shows the floor's gathered light: {blended} over its own {opaque}"
    );
}
