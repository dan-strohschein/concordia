//! Specular light without traced reflections (M9 9.7d): on Photon's medium tier, which traces no
//! reflections, a metal surface with no environment reads the light the screen gather measured
//! round it (irradiance / π) rather than nothing; probe GI, and any scene with an environment,
//! are unchanged by that: the environment's prefiltered light, occluded by 9.8b2's sky
//! visibility, or nothing for probes without one.

use concordia_assets::{ImageSettings, Material, MaterialNode, Slab};
use concordia_core::math::{Quat, Vec3};
use concordia_material::dfg::{multiscatter_gain, specular_albedo};

use super::reflection_tests::{EYE, GLOW_BOX, SIZE, TARGET, floor_point};
use super::technique::{PhotonSettings, PhotonTechnique, Tracing};
use super::test_support::{Boxes, known_gap};
use crate::gi::probe_technique::ProbeTechnique;
use crate::gi::technique::Technique;
use crate::ibl::{
    Equirect, PREFILTER_SAMPLES, SPECULAR_LEVELS, eval_sh9, prefilter, sh9_irradiance, to_texture,
};
use crate::{Camera, Environment, Image, Projection, Renderer, Tonemap, View};

/// Exposure (EV100): the floor bright enough to measure, near the box unclipped.
const EV100: f32 = 1.0;
/// Frames for the gather to settle.
const SETTLE: u32 = 16;
/// The metal floor's roughness.
const ROUGHNESS: f32 = 0.3;

/// The environment the scenes with one use (at intensity 1).
fn sky() -> concordia_assets::TextureData {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/hdri/kloofendal_48d_partly_cloudy_puresky_512.hdr"
    ))
    .unwrap();
    concordia_assets::decode_image(&bytes, &ImageSettings::default()).unwrap()
}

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
        Self::with_box(technique, glow, environment, GLOW_BOX)
    }

    /// The same with the glowing box at `glow_box` (its centre and size).
    fn with_box(
        technique: Box<dyn Technique>,
        glow: f32,
        environment: bool,
        glow_box: (Vec3, Vec3),
    ) -> Option<Self> {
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
        boxes.block(&glow, glow_box.0, glow_box.1);
        let camera = boxes.spawn_at(EYE, look(EYE, TARGET));
        let lens = Camera {
            exposure_ev100: EV100,
            tonemap: Tonemap::Linear,
            ..Camera::reference()
        };
        boxes.world.insert(camera, lens).unwrap();
        if environment {
            let map = boxes.assets.insert_texture("sky", sky());
            let id = boxes.spawn_at(Vec3::ZERO, Quat::IDENTITY);
            let sky = Environment {
                map,
                intensity: 1.0,
                skybox: false,
                material: None,
                background: None,
                ambient: Default::default(),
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
            rigs: Vec::new(),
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
        ..Camera::reference()
    }
    .exposure();
    let mut checked = 0;
    for (x, y) in floor_pixels() {
        let e = gathered[(y / 2 * w + x / 2) as usize][1] / std::f32::consts::PI;
        let p = floor_point(x / 2, y / 2).expect("a floor pixel");
        let nov = (EYE - p).normalize().y.clamp(0.0, 1.0);
        let [a, b] = specular_albedo(nov, ROUGHNESS);
        let want = exposure * e * white_metal(a, b);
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

/// Rec. 709 luminance, as `sky_visibility` weighs light.
fn luminance(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// The gather's irradiance (luminance) at an upward normal under the open sky: its misses read
/// the SH9 irradiance / π, so the sky is convolved twice (bands 1 and 2 scaled again by 2/3 and
/// 1/4).
fn open_sky(source: &Equirect) -> f32 {
    let mut sh = sh9_irradiance(source);
    for (i, coef) in sh.iter_mut().enumerate() {
        let a = [1.0, 2.0 / 3.0, 0.25][usize::from(i > 0) + usize::from(i > 3)];
        *coef = coef.map(|v| v * a);
    }
    luminance(eval_sh9(&sh, Vec3::Y))
}

/// #235's open sky (M9 9.8b2's known gap): the box moved 40 m away, so nothing over the floor
/// hides the sky, on the medium tier with the radiance cache on (the default). `sky_visibility`
/// should read about 1 there (0.96–1 with the cache off); with the cache its misses' radiance
/// falls short of the sky's and the floor reads about 0.8. Bar: the floor's mean visibility at
/// least 0.95, judged as its shortfall (1 − visibility ≤ 0.05) against the known gap in
/// `tests/golden/m4_reference/m9_sky_gaps.ron` (fixed in M7 7.0d).
#[test]
fn open_sky_visibility_with_the_radiance_cache_is_a_known_gap() {
    let open = open_sky(&Equirect::from_texture(&sky()).unwrap());
    // The floor's mean sky visibility under `technique`, with the box 40 m away.
    let visibility = |technique: Box<dyn Technique>| {
        let far = (Vec3::new(40.0, 0.4, 40.0), GLOW_BOX.1);
        let mut scene = Scene::with_box(technique, 5.0, true, far)?;
        scene.settle();
        let (gathered, (w, _)) = scene
            .renderer
            .read_screen_gi()
            .expect("the medium tier gathers diffuse light");
        let pixels = floor_pixels();
        assert!(pixels.len() > 50, "{} floor pixels", pixels.len());
        let sum: f32 = pixels
            .iter()
            .map(|&(x, y)| {
                let g = gathered[(y / 2 * w + x / 2) as usize];
                (luminance([g[0], g[1], g[2]]) / open).min(1.0)
            })
            .sum();
        Some(sum / pixels.len() as f32)
    };
    // Without the cache the open sky meets the bar: nothing in the scene hides it.
    let uncached = Box::new(PhotonTechnique::new(PhotonSettings {
        reflect: None,
        tracing: Tracing::Software,
        radiance: None,
        ..PhotonSettings::fast()
    }));
    let Some(without) = visibility(uncached) else {
        return;
    };
    assert!(
        without >= 0.95,
        "without the radiance cache the open sky reads {without}, under 0.95"
    );
    let Some(visibility) = visibility(medium()) else {
        return;
    };
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/golden/m4_reference/m9_sky_gaps.ron"
    );
    let gaps = known_gap::GateGaps::from_text(&std::fs::read_to_string(path).unwrap()).unwrap();
    let bar = gaps.bar("open_sky_shortfall").unwrap();
    let name = "medium_cache";
    let verdict = known_gap::judge(
        name,
        1.0 - visibility,
        bar.limit,
        bar.software.get(name),
        gaps.margin,
    );
    println!("open sky visibility {visibility:.4} (without the cache {without:.4}): {verdict:?}");
    verdict.unwrap();
}

#[test]
fn medium_tier_metal_with_an_environment_reflects_the_occluded_environment() {
    // What the renderer uploads: SH9 and the prefiltered levels, at the GPU's half precision.
    let source = Equirect::from_texture(&sky()).unwrap();
    let open = open_sky(&source);
    let levels: Vec<Equirect> = prefilter(&source, SPECULAR_LEVELS, PREFILTER_SAMPLES)
        .iter()
        .map(|level| Equirect::from_texture(&to_texture(level)).unwrap())
        .collect();
    // `prefiltered`: the two levels round the roughness, blended.
    let lod = ROUGHNESS * (SPECULAR_LEVELS - 1) as f32;
    let (lo, t) = (lod.floor() as usize, lod.fract());
    let prefiltered = |r: Vec3| {
        let (a, b) = (levels[lo].sample(r)[1], levels[lo + 1].sample(r)[1]);
        a + (b - a) * t
    };
    let exposure = Camera {
        exposure_ev100: EV100,
        ..Camera::reference()
    }
    .exposure();
    for glow in [5.0, 10.0] {
        let Some(mut scene) = Scene::new(medium(), glow, true) else {
            return;
        };
        let image = scene.settle();
        let (gathered, (w, _)) = scene
            .renderer
            .read_screen_gi()
            .expect("the medium tier gathers diffuse light");
        let (mut checked, mut occluded) = (0, 0);
        for (x, y) in floor_pixels() {
            let g = gathered[(y / 2 * w + x / 2) as usize];
            // 9.8b2's sky visibility: the gathered irradiance over the environment's unoccluded
            // irradiance (by luminance, at most 1). Both sides carry the exposure.
            let visibility = (luminance([g[0], g[1], g[2]]) / open).min(1.0);
            let p = floor_point(x / 2, y / 2).expect("a floor pixel");
            let v = (EYE - p).normalize();
            let r = Vec3::new(-v.x, v.y, -v.z);
            let [a, b] = specular_albedo(v.y.clamp(0.0, 1.0), ROUGHNESS);
            // A metal of F0 = 1: exposure × the environment's split-sum reflection × visibility
            // (not the gathered light / π, which is for scenes without an environment).
            let want = exposure * prefiltered(r) * visibility * white_metal(a, b);
            if !(0.03..=0.95).contains(&want) {
                continue;
            }
            let got = linear(&image, x, y);
            assert!(
                (got - want).abs() <= 0.05 * want + 0.004,
                "{glow} nits, pixel {x},{y} shows {got}; the environment's reflection × the sky \
                 visibility {visibility} gives {want}"
            );
            checked += 1;
            if visibility < 0.9 {
                occluded += 1;
            }
        }
        assert!(checked > 50, "{glow} nits: {checked} floor pixels checked");
        // The box hides some sky (and the radiance cache reads the open sky dim; see 9.8b2's
        // gaps): without pixels well under 1 the visibility would go untested.
        assert!(
            occluded > 50,
            "{glow} nits: {occluded} pixels see the sky occluded"
        );
    }
}

/// The split-sum reflectance of a metal of F0 = 1 with its multiple-scattering gain (M21 21.130).
fn white_metal(a: f32, b: f32) -> f32 {
    (a + b) * multiscatter_gain(Vec3::ONE, [a, b]).x
}
