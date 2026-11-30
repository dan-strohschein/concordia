//! Specular light without traced reflections (M9 9.7d): on Photon's medium tier, which traces no
//! reflections, a metal surface with no environment reads the light the screen gather measured
//! round it (irradiance / π) rather than nothing; probe GI, and any scene with an environment,
//! are unchanged (the environment's prefiltered light, or nothing for probes without one).

use concordia_assets::{ImageSettings, Material, MaterialNode, Slab};
use concordia_core::math::{Quat, Vec3};
use concordia_material::dfg::specular_albedo;

use super::reflection_tests::{EYE, GLOW_BOX, SIZE, TARGET, floor_point};
use super::technique::{PhotonSettings, PhotonTechnique, Tracing};
use super::test_support::Boxes;
use crate::gi::probe_technique::ProbeTechnique;
use crate::gi::technique::Technique;
use crate::{Camera, Environment, Image, Projection, Renderer, Tonemap, View};

/// Exposure (EV100): the floor bright enough to measure, near the box unclipped.
const EV100: f32 = 1.0;
/// Frames for the gather to settle.
const SETTLE: u32 = 16;
/// The metal floor's roughness.
const ROUGHNESS: f32 = 0.3;

/// Photon's medium tier: no reflections gathers, the distance-field tracer.
fn medium() -> Box<dyn Technique> {
    Box::new(PhotonTechnique::new(PhotonSettings {
        reflect: None,
        tracing: Tracing::Software,
        ..PhotonSettings::fast()
    }))
}

fn probes() -> Box<dyn Technique> {
    Box::new(ProbeTechnique::new(crate::gi::GiSettings::default()))
}

/// A metal floor (no diffuse: everything it shows is specular) by a box glowing `glow` nits, seen
/// from `EYE` through a linear camera, under `technique`, with or without an environment.
struct Scene {
    renderer: Renderer,
    boxes: Boxes,
}

impl Scene {
    fn new(technique: Box<dyn Technique>, glow: f32, environment: bool) -> Option<Self> {
        let device = crate::test_gpu::device()?;
        let mut renderer = Renderer::new(device, Box::new(crate::test_gpu::compiler())).unwrap();
        renderer.plug_gi_technique(technique);
        let mut boxes = Boxes::new();
        let metal = Slab {
            base_color: [1.0; 4],
            metallic: 1.0,
            roughness: ROUGHNESS,
            ..Slab::default()
        };
        let metal = boxes.assets.insert_material(
            "metal",
            Material {
                nodes: [("s".to_owned(), MaterialNode::Slab(metal))].into(),
                root: "s".to_owned(),
                ..Material::default()
            },
        );
        let glow = boxes.material("glow", 0.0, glow);
        boxes.block(
            &metal,
            Vec3::new(0.0, -0.1, 0.0),
            Vec3::new(10.0, 0.2, 10.0),
        );
        boxes.block(&glow, GLOW_BOX.0, GLOW_BOX.1);
        let camera = boxes.spawn_at(EYE, look(EYE, TARGET));
        let lens = Camera {
            exposure_ev100: EV100,
            tonemap: Tonemap::Linear,
            ..Camera::default()
        };
        boxes.world.insert(camera, lens).unwrap();
        if environment {
            let bytes = std::fs::read(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/fixtures/hdri/kloofendal_48d_partly_cloudy_puresky_512.hdr"
            ))
            .unwrap();
            let texture =
                concordia_assets::decode_image(&bytes, &ImageSettings::default()).unwrap();
            let map = boxes.assets.insert_texture("sky", texture);
            let id = boxes.spawn_at(Vec3::ZERO, Quat::IDENTITY);
            let sky = Environment {
                map,
                intensity: 1.0,
                skybox: false,
            };
            boxes.world.insert(id, sky).unwrap();
        }
        Some(Self { renderer, boxes })
    }

    /// The image after `SETTLE` frames.
    fn settle(&mut self) -> Image {
        let request = crate::RenderRequest {
            camera: None,
            view: None,
            width: SIZE,
            height: SIZE,
            overlays: None,
            view_mode: crate::ViewMode::default(),
            debug: Vec::new(),
            ui: Default::default(),
        };
        let mut last = None;
        for _ in 0..SETTLE {
            let world = crate::RenderWorld::extract(&self.boxes.world);
            last = Some(
                self.renderer
                    .render(&world, &mut self.boxes.assets, &request)
                    .unwrap(),
            );
        }
        last.expect("at least one frame")
    }
}

fn look(eye: Vec3, target: Vec3) -> Quat {
    let view = View {
        eye,
        target,
        projection: Projection::default(),
    };
    view.world_matrix()
        .unwrap()
        .to_scale_rotation_translation()
        .1
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// The image's linear green at full-resolution pixel (`x`, `y`).
fn linear(image: &Image, x: u32, y: u32) -> f32 {
    srgb_to_linear(f32::from(image.rgba[((y * image.width + x) * 4 + 1) as usize]) / 255.0)
}

/// The floor's full-resolution pixels (the top-left one of each half-resolution floor texel)
/// away from the box's outline, where antialiasing mixes the box in: every half-resolution
/// neighbour is floor too.
fn floor_pixels() -> Vec<(u32, u32)> {
    let floor = |x: i64, y: i64| {
        x >= 0
            && y >= 0
            && x < i64::from(SIZE / 2)
            && y < i64::from(SIZE / 2)
            && floor_point(x as u32, y as u32).is_some()
    };
    (0..SIZE / 2)
        .flat_map(|y| (0..SIZE / 2).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let (x, y) = (i64::from(x), i64::from(y));
            (-1..=1).all(|dy| (-1..=1).all(|dx| floor(x + dx, y + dy)))
        })
        .map(|(x, y)| (2 * x, 2 * y))
        .collect()
}

#[test]
fn medium_tier_metal_without_environment_reflects_the_gathered_light() {
    let Some(mut scene) = Scene::new(medium(), 5.0, false) else {
        return;
    };
    let image = scene.settle();
    let (gathered, (w, _)) = scene
        .renderer
        .read_screen_gi()
        .expect("the medium tier gathers diffuse light");
    // A metal of F0 = 1 shows exposure × (E / π) × (A + B): the gathered light round it, by the
    // split-sum reflectance of its roughness at its N·V.
    let exposure = Camera {
        exposure_ev100: EV100,
        ..Camera::default()
    }
    .exposure();
    let mut checked = 0;
    for (x, y) in floor_pixels() {
        let e = gathered[(y / 2 * w + x / 2) as usize][1] / std::f32::consts::PI;
        let p = floor_point(x / 2, y / 2).expect("a floor pixel");
        let nov = (EYE - p).normalize().y.clamp(0.0, 1.0);
        let [a, b] = specular_albedo(nov, ROUGHNESS);
        let want = exposure * e * (a + b);
        if !(0.03..=0.95).contains(&want) {
            continue;
        }
        let got = linear(&image, x, y);
        assert!(
            (got - want).abs() <= 0.05 * want + 0.004,
            "pixel {x},{y} shows {got}; the gathered light gives {want} (black before 9.7d)"
        );
        checked += 1;
    }
    assert!(checked > 50, "{checked} floor pixels checked");
}

#[test]
fn probe_gi_metal_without_environment_stays_unlit_by_reflections() {
    let Some(mut scene) = Scene::new(probes(), 5.0, false) else {
        return;
    };
    let image = scene.settle();
    for (x, y) in floor_pixels() {
        let got = linear(&image, x, y);
        assert!(got <= 1.0 / 255.0, "pixel {x},{y}: {got}, as before 9.7d");
    }
}

#[test]
fn medium_tier_metal_with_an_environment_reflects_the_environment() {
    let images: Vec<Image> = [5.0, 10.0]
        .into_iter()
        .filter_map(|glow| Scene::new(medium(), glow, true).map(|mut s| s.settle()))
        .collect();
    let [dim, bright] = images.as_slice() else {
        return;
    };
    let pixels = floor_pixels();
    let lit = pixels
        .iter()
        .filter(|&&(x, y)| linear(dim, x, y) > 0.01)
        .count();
    assert!(lit > 50, "the environment lights the floor ({lit} pixels)");
    for (x, y) in pixels {
        let i = ((y * SIZE + x) * 4) as usize;
        let (a, b) = (dim.rgba[i + 1], bright.rgba[i + 1]);
        assert!(
            a.abs_diff(b) <= 1,
            "pixel {x},{y}: the environment's, not the gathered light ({a} at 5 nits, {b} at 10)"
        );
    }
}
