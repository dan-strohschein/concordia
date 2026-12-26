//! Per-closure reflections (M9 9.7c): each of a slab stack's lobes (the first closure's, the
//! second's, and a haze lobe) gets its own traced reflection, which the forward pass reads for
//! that lobe in place of the environment's light; and the reflections' temporal stability while
//! the camera moves. The scene is `reflection_tests`' (a floor, a 5-nit box, a uniform sky), seen
//! through a camera with a linear tonemap so the final image can be checked against the lobes.

use concordia_assets::{Haze, Material, MaterialNode, Slab};
use concordia_core::math::{Mat4, Vec3, Vec4};
use concordia_material::dfg::{multiscatter_gain, specular_albedo};
use concordia_material::slab_transmittance;
use concordia_render_types::view_matrix;

use super::gather::ReflectionLobe;
use super::reflection_tests::{
    EYE, GLOW, GLOW_BOX, SIZE, SKY, Seen, TARGET, floor_point, hit_box, seen, sky,
};
use super::technique::{PhotonSettings, PhotonTechnique};
use super::test_support::Boxes;
use concordia_core::id::EntityId;
use concordia_scene::builtin::Transform;

use crate::{Camera, Image, Projection, Renderer, Tonemap, View};

/// The camera's exposure value: the box's 5 nits stay under 1 after a metal's reflectance.
const EV100: f32 = 2.5;
/// Frames to settle the gathers before reading.
const SETTLE: u32 = 16;

/// A clear coat (a mirror) over a rough metal base.
fn coat() -> Slab {
    Slab {
        base_color: [0.0, 0.0, 0.0, 1.0],
        roughness: 0.0,
        transmittance: [1.0; 3],
        ..Slab::default()
    }
}

fn rough_metal() -> Slab {
    Slab {
        base_color: [1.0; 4],
        metallic: 1.0,
        roughness: 0.45,
        ..Slab::default()
    }
}

fn coated() -> Material {
    Material {
        nodes: [
            ("coat".to_owned(), MaterialNode::Slab(coat())),
            ("base".to_owned(), MaterialNode::Slab(rough_metal())),
            (
                "paint".to_owned(),
                MaterialNode::Vertical {
                    top: "coat".to_owned(),
                    bottom: "base".to_owned(),
                },
            ),
        ]
        .into(),
        root: "paint".to_owned(),
        ..Material::default()
    }
}

fn one_slab(slab: Slab) -> Material {
    Material {
        nodes: [("s".to_owned(), MaterialNode::Slab(slab))].into(),
        root: "s".to_owned(),
        ..Material::default()
    }
}

/// A mirror metal with a rough haze lobe over half its reflection.
fn hazy_mirror() -> Slab {
    Slab {
        base_color: [1.0; 4],
        metallic: 1.0,
        roughness: 0.0,
        haze: Some(Haze {
            roughness: 0.5,
            weight: 0.5,
        }),
        ..Slab::default()
    }
}

/// The floor, the box and a camera at `EYE` under Photon with the test sky.
struct Scene {
    renderer: Renderer,
    boxes: Boxes,
    camera: EntityId,
}

impl Scene {
    fn new(settings: PhotonSettings, floor: Material) -> Option<Self> {
        let device = crate::test_gpu::device()?;
        let mut renderer = Renderer::new(device, Box::new(crate::test_gpu::compiler())).unwrap();
        renderer.plug_gi_technique(Box::new(PhotonTechnique::with_sky(settings, sky())));
        let mut boxes = Boxes::new();
        let floor = boxes.assets.insert_material("floor", floor);
        let glow = boxes.material("glow", 0.0, GLOW);
        boxes.block(
            &floor,
            Vec3::new(0.0, -0.1, 0.0),
            Vec3::new(10.0, 0.2, 10.0),
        );
        boxes.block(&glow, GLOW_BOX.0, GLOW_BOX.1);
        let camera = boxes.spawn_at(EYE, look(EYE, TARGET));
        let lens = Camera {
            exposure_ev100: EV100,
            tonemap: Tonemap::Linear,
            ..Camera::reference()
        };
        boxes.world.insert(camera, lens).unwrap();
        Some(Self {
            renderer,
            boxes,
            camera,
        })
    }

    /// Moves the camera to `eye`, looking at `target`.
    fn aim(&mut self, eye: Vec3, target: Vec3) {
        let t = Transform {
            translation: eye,
            rotation: look(eye, target),
            ..Default::default()
        };
        self.boxes.world.insert(self.camera, t).unwrap();
    }

    /// One frame through the camera.
    fn frame(&mut self) -> Image {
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
        let world = crate::RenderWorld::extract(&self.boxes.world);
        self.renderer
            .render(&world, &mut self.boxes.assets, &request)
            .unwrap()
    }

    /// `SETTLE` frames, returning the last.
    fn settle(&mut self) -> Image {
        (1..SETTLE).for_each(|_| drop(self.frame()));
        self.frame()
    }

    /// A lobe's reflections (half resolution, green channel, physical radiance).
    fn lobe(&self, lobe: ReflectionLobe) -> Vec<f32> {
        let (texels, (w, h)) = self
            .renderer
            .read_screen_reflection(lobe)
            .unwrap_or_else(|| panic!("Photon traces the {lobe:?} lobe"));
        assert_eq!((w, h), (SIZE / 2, SIZE / 2));
        texels.iter().map(|t| t[1]).collect()
    }
}

fn look(eye: Vec3, target: Vec3) -> concordia_core::math::Quat {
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

/// The final image's linear green at full-resolution pixel (`x`, `y`).
fn linear(image: &Image, x: u32, y: u32) -> f32 {
    srgb_to_linear(f32::from(image.rgba[((y * image.width + x) * 4 + 1) as usize]) / 255.0)
}

/// N·V on the floor at full-resolution pixel (`x`, `y`) of the camera at `EYE`.
fn floor_nov(x: u32, y: u32) -> f32 {
    let p = floor_point(x / 2, y / 2).expect("a floor pixel");
    (EYE - p).normalize().y.clamp(0.0, 1.0)
}

/// The split-sum reflectance F0·A + B of a lobe at (N·V, roughness), with its multiple-scattering
/// gain (M21 21.130).
fn reflectance(f0: f32, nov: f32, roughness: f32) -> f32 {
    let [a, b] = specular_albedo(nov, roughness);
    (f0 * a + b) * multiscatter_gain(Vec3::splat(f0), [a, b]).x
}

/// Half-resolution floor pixels whose mirror clearly sees the box or the sky.
fn floor_pixels() -> Vec<(u32, u32, Seen)> {
    let half = SIZE / 2;
    (0..half * half)
        .filter_map(|i| {
            let (x, y) = (i % half, i / half);
            seen(x, y).map(|s| (x, y, s))
        })
        .collect()
}

/// Checks the final image at every floor pixel against `expected` (linear, before exposure) of
/// the half-resolution pixel's index and the full-resolution pixel's N·V.
fn assert_composed(image: &Image, what: &str, expected: impl Fn(usize, f32) -> f32) {
    let exposure = Camera {
        exposure_ev100: EV100,
        ..Camera::reference()
    }
    .exposure();
    let mut checked = 0;
    for (x, y, _) in floor_pixels() {
        let i = (y * (SIZE / 2) + x) as usize;
        // Away from the box's outline (antialiased edges mix it in).
        let inside = [(0, 1), (2, 1), (1, 0), (1, 2)].iter().all(|(dx, dy)| {
            floor_point((x + dx).saturating_sub(1), (y + dy).saturating_sub(1)).is_some()
        });
        if !inside {
            continue;
        }
        let want = exposure * expected(i, floor_nov(2 * x, 2 * y));
        if want < 0.03 || want > 0.95 {
            continue;
        }
        let got = linear(image, 2 * x, 2 * y);
        assert!(
            (got - want).abs() <= 0.05 * want + 0.004,
            "{what}: pixel {},{} shows {got}, its lobes give {want}",
            2 * x,
            2 * y
        );
        checked += 1;
    }
    assert!(checked > 100, "{what}: {checked} pixels checked");
}

/// The mean of `values` over the floor pixels that see `class`.
fn mean_over(values: &[f32], class: Seen) -> f32 {
    let picked: Vec<f32> = floor_pixels()
        .into_iter()
        .filter(|p| p.2 == class)
        .map(|(x, y, _)| values[(y * (SIZE / 2) + x) as usize])
        .collect();
    assert!(picked.len() > 20, "{} pixels see {class:?}", picked.len());
    picked.iter().sum::<f32>() / picked.len() as f32
}

#[test]
fn clear_coat_reflects_twice() {
    let Some(mut scene) = Scene::new(PhotonSettings::fast(), coated()) else {
        return;
    };
    let image = scene.settle();
    let coat_lobe = scene.lobe(ReflectionLobe::First);
    let base_lobe = scene.lobe(ReflectionLobe::Second);
    // The coat is a mirror: its lobe sees the box and the sky exactly.
    for (x, y, class) in floor_pixels() {
        let got = coat_lobe[(y * (SIZE / 2) + x) as usize];
        let want = if class == Seen::Glow { GLOW } else { SKY };
        assert!(
            (got - want).abs() <= 0.1 * want,
            "coat lobe at {x},{y}: {want}, got {got}"
        );
    }
    // The base's lobe is traced too, and it is its own: rough, so the box spreads into it.
    for (x, y, _) in floor_pixels() {
        let got = base_lobe[(y * (SIZE / 2) + x) as usize];
        assert!(got >= 0.5 * SKY, "base lobe at {x},{y}: {got}, no light");
    }
    let (coat_box, base_box) = (
        mean_over(&coat_lobe, Seen::Glow),
        mean_over(&base_lobe, Seen::Glow),
    );
    eprintln!("box seen by the coat's lobe {coat_box}, by the base's {base_box}");
    assert!(
        base_box <= 0.85 * coat_box,
        "the base's rough lobe sees less of the box than the mirror coat: {base_box} vs {coat_box}"
    );
    // The forward pass lights each closure from its own lobe: coat + T² × base.
    let (top, bottom) = (coat(), rough_metal());
    assert_composed(&image, "coat over base", |i, nov| {
        let t = slab_transmittance(&top, nov).y;
        coat_lobe[i] * reflectance(0.08 * top.specular, nov, top.roughness)
            + t * t * base_lobe[i] * reflectance(1.0, nov, bottom.roughness)
    });
}

#[test]
fn haze_lobe_is_traced_on_its_own() {
    let Some(mut scene) = Scene::new(PhotonSettings::fast(), one_slab(hazy_mirror())) else {
        return;
    };
    let image = scene.settle();
    let sharp = scene.lobe(ReflectionLobe::First);
    let hazy = scene.lobe(ReflectionLobe::Haze);
    let (sharp_box, hazy_box) = (mean_over(&sharp, Seen::Glow), mean_over(&hazy, Seen::Glow));
    eprintln!("box seen by the sharp lobe {sharp_box}, by the haze {hazy_box}");
    assert!(
        hazy_box <= 0.85 * sharp_box && mean_over(&hazy, Seen::Sky) >= 0.5 * SKY,
        "the haze lobe is traced and rough: box {hazy_box} vs {sharp_box}"
    );
    let slab = hazy_mirror();
    let haze = slab.haze.unwrap();
    assert_composed(&image, "hazy mirror", |i, nov| {
        (1.0 - haze.weight) * sharp[i] * reflectance(1.0, nov, slab.roughness)
            + haze.weight * hazy[i] * reflectance(1.0, nov, haze.roughness)
    });
}

#[test]
fn one_slab_material_reads_only_its_first_lobe() {
    let slab = Slab {
        base_color: [0.9, 0.8, 0.7, 1.0],
        metallic: 1.0,
        roughness: 0.3,
        ..Slab::default()
    };
    let Some(mut scene) = Scene::new(PhotonSettings::fast(), one_slab(slab.clone())) else {
        return;
    };
    let image = scene.settle();
    let first = scene.lobe(ReflectionLobe::First);
    // No drawn material has the lobe, so its gather never runs (M7 7.0d; it traced zeros before).
    for lobe in [ReflectionLobe::Second, ReflectionLobe::Haze] {
        assert!(
            scene.renderer.read_screen_reflection(lobe).is_none(),
            "one slab traces no {lobe:?} lobe"
        );
    }
    assert_composed(&image, "one slab", |i, nov| {
        first[i] * reflectance(slab.base_color[1], nov, slab.roughness)
    });
}

/// The camera's world → clip at `eye` looking at `target`.
fn view_proj(eye: Vec3, target: Vec3) -> Mat4 {
    let view = View {
        eye,
        target,
        projection: Projection::default(),
    };
    view.projection.matrix(1.0).unwrap() * view_matrix(&view.world_matrix().unwrap())
}

/// `image`'s linear green at continuous pixel position `p`, bilinearly.
fn bilinear(image: &Image, p: (f32, f32)) -> f32 {
    let (fx, fy) = (p.0 - 0.5, p.1 - 0.5);
    let (x0, y0) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - x0, fy - y0);
    let at = |x: f32, y: f32| linear(image, x as u32, y as u32);
    let (x0, y0) = (x0.max(0.0), y0.max(0.0));
    let (x1, y1) = (
        (x0 + 1.0).min(SIZE as f32 - 1.0),
        (y0 + 1.0).min(SIZE as f32 - 1.0),
    );
    let top = at(x0, y0) * (1.0 - tx) + at(x1, y0) * tx;
    let bottom = at(x0, y1) * (1.0 - tx) + at(x1, y1) * tx;
    top * (1.0 - ty) + bottom * ty
}

/// Where world point `p` lands in the image (pixels), if well inside it and not behind the box.
fn project(p: Vec3, eye: Vec3, target: Vec3) -> Option<(f32, f32)> {
    let c = view_proj(eye, target) * Vec4::new(p.x, p.y, p.z, 1.0);
    if c.w <= 0.0
        || hit_box(eye, (p - eye).normalize(), GLOW_BOX, 0.1)
            .is_some_and(|t| t < (p - eye).length())
    {
        return None;
    }
    let (x, y) = (
        (c.x / c.w * 0.5 + 0.5) * SIZE as f32,
        (0.5 - c.y / c.w * 0.5) * SIZE as f32,
    );
    let margin = 3.0;
    (x > margin && y > margin && x < SIZE as f32 - margin && y < SIZE as f32 - margin)
        .then_some((x, y))
}

/// The flicker of the coated floor while the camera strafes 2 cm a frame for `FRAMES` frames,
/// after settling; each track is one floor point's brightness, reprojected into every frame.
fn strafe_flicker(settings: PhotonSettings) -> Option<f32> {
    const FRAMES: usize = 24;
    let mut scene = Scene::new(settings, coated())?;
    let offset = |k: usize| Vec3::new(-0.24 + 0.02 * k as f32, 0.0, 0.0);
    scene.aim(EYE + offset(0), TARGET + offset(0));
    scene.settle();
    let frames: Vec<(Image, Vec3)> = (0..FRAMES)
        .map(|k| {
            scene.aim(EYE + offset(k), TARGET + offset(k));
            (scene.frame(), offset(k))
        })
        .collect();
    let points = (0..40).flat_map(|i| {
        (0..40).map(move |j| Vec3::new(-2.0 + 0.1 * i as f32, 0.0, -1.5 + 0.1 * j as f32))
    });
    let tracks: Vec<Vec<f32>> = points
        .filter_map(|p| {
            frames
                .iter()
                .map(|(image, o)| project(p, EYE + *o, TARGET + *o).map(|px| bilinear(image, px)))
                .collect::<Option<Vec<f32>>>()
        })
        .collect();
    assert!(
        tracks.len() > 200,
        "{} floor points stay in view",
        tracks.len()
    );
    Some(concordia_testkit::flicker::temporal_flicker(&tracks).unwrap())
}

#[test]
fn reflections_are_stable_under_camera_motion() {
    let Some(filtered) = strafe_flicker(PhotonSettings::fast()) else {
        return;
    };
    // The same motion with the reflections' history off: every frame's rays alone.
    let mut raw = PhotonSettings::fast();
    raw.reflect.as_mut().expect("fast traces reflections").floor = 1.0;
    let unfiltered = strafe_flicker(raw).unwrap();
    eprintln!("flicker: {filtered} (history off: {unfiltered})");
    assert!(
        filtered <= FLICKER_LIMIT && filtered <= 0.5 * unfiltered,
        "the coated floor flickers {filtered} under motion (limit {FLICKER_LIMIT}; history off \
         {unfiltered})"
    );
}

/// The most flicker allowed: measured 0.024 on the RTX 3090 (2026-11-29), against 0.19 with the
/// reflections' history off; the limit leaves room for other backends' noise.
const FLICKER_LIMIT: f32 = 0.04;

/// M7 7.0d: a lobe's reflections gather runs only while a drawn material has that lobe (M9 9.9b
/// measured the high tier paying for `gi.reflect_second` and `gi.reflect_haze` with nothing in
/// view needing them). One closure without haze per surface: neither runs; a clear-coated block
/// drawn: both do (a coat merged under the closure budget keeps its highlight as haze).
#[test]
fn lobe_gathers_run_only_when_a_drawn_material_has_the_lobe() {
    let Some(mut s) = Scene::new(PhotonSettings::fast(), one_slab(rough_metal())) else {
        return;
    };
    let passes = |s: &mut Scene| {
        (0..3).for_each(|_| drop(s.frame()));
        s.renderer.stats().gi.passes.clone()
    };
    let single = passes(&mut s);
    assert!(single.iter().any(|p| p == "gi.reflect"), "{single:?}");
    for lobe in ["gi.reflect_second", "gi.reflect_haze"] {
        assert!(
            !single.iter().any(|p| p == lobe),
            "{lobe} without a material needing it: {single:?}"
        );
    }
    let coated = s.boxes.assets.insert_material("coated", coated());
    s.boxes.block(&coated, Vec3::new(2.0, 0.5, 1.0), Vec3::ONE);
    let both = passes(&mut s);
    for lobe in ["gi.reflect", "gi.reflect_second", "gi.reflect_haze"] {
        assert!(
            both.iter().any(|p| p == lobe),
            "{lobe} with a coated block drawn: {both:?}"
        );
    }
}
