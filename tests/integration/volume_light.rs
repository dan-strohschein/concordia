//! Photon in the volume (M9 9.8b1): the renderer's froxel lighting volume, fed from GI's radiance
//! cache, lights fog (its in-scattered bounce light) and translucent surfaces (their indirect
//! diffuse light), against the path tracer's indirect light (9.6c's `LightPaths::Indirect`; the
//! renderer's `gi_only` view), in a closed room lit by a point light. Each case is judged against
//! its bar with the known gaps in `tests/golden/m4_reference/m9_volume_gaps.ron`. GPU cases skip
//! without a device unless one is required.

use std::path::Path;
use std::sync::Arc;

use concordia_assets::{AlphaMode, Material, MaterialNode, MeshRenderer, Slab};
use concordia_core::id::DeterministicIdGen;
use concordia_core::math::{Quat, Vec3};
use concordia_render::gi::{Gi, GiTechnique};
use concordia_render::{
    Camera, Fog, Image, MemoryAssets, Msaa, PointLight, Projection, RenderRequest, RenderWorld,
    Renderer, Tonemap, ViewMode,
};
use concordia_scene::builtin::Transform;
use concordia_terra::World;

const SIZE: u32 = 64;
/// The camera, near the room's +Z end, looking down its length at the black far wall.
const EYE: Vec3 = Vec3::new(0.0, 1.5, 3.4);
const TARGET: Vec3 = Vec3::new(0.0, 1.5, -4.0);
/// The room's inside: 6 m across, 3 m high, 8 m long.
const LO: Vec3 = Vec3::new(-3.0, 0.0, -4.0);
const HI: Vec3 = Vec3::new(3.0, 3.0, 4.0);
const WALL: f32 = 0.2;
/// Frames GI settles before an image is compared.
const FRAMES: u32 = 64;
/// The translucent panel's coverage and centre.
const ALPHA: f32 = 0.6;
const PANEL: Vec3 = Vec3::new(0.0, 1.5, -1.5);
/// The rows and columns that see the black far wall (and only fog in front of it).
const BAND_ROWS: std::ops::Range<u32> = 20..44;
const BAND_COLS: std::ops::Range<u32> = 8..56;
/// The panel's inside in the image (it spans about rows and columns 22..42).
const PANEL_PX: std::ops::Range<u32> = 25..39;

struct Scene {
    world: World,
    ids: DeterministicIdGen,
    assets: MemoryAssets,
}

impl Scene {
    fn place(
        &mut self,
        mesh: &str,
        material: &Material,
        name: &str,
        at: Vec3,
        rotation: Quat,
        scale: Vec3,
    ) {
        let material = self.assets.insert_material(name, material.clone());
        let id = self.world.spawn(&mut self.ids).unwrap();
        let t = Transform {
            translation: at,
            rotation,
            scale,
        };
        self.world.insert(id, t).unwrap();
        let renderer = MeshRenderer {
            mesh: format!("builtin:mesh/{mesh}").parse().unwrap(),
            material,
            cast_shadows: true,
            ..Default::default()
        };
        self.world.insert(id, renderer).unwrap();
    }

    fn spawn<T: concordia_terra::Component>(&mut self, at: Vec3, rotation: Quat, component: T) {
        let id = self.world.spawn(&mut self.ids).unwrap();
        let t = Transform {
            translation: at,
            rotation,
            ..Transform::default()
        };
        self.world.insert(id, t).unwrap();
        self.world.insert(id, component).unwrap();
    }

    /// One frame in `mode`.
    fn render(&mut self, r: &mut Renderer, mode: ViewMode) -> Image {
        let world = RenderWorld::extract(&self.world);
        let request = RenderRequest {
            camera: None,
            view: None,
            width: SIZE,
            height: SIZE,
            overlays: None,
            view_mode: mode,
            debug: Vec::new(),
            rigs: Vec::new(),
            ui: Default::default(),
        };
        r.render(&world, &mut self.assets, &request)
            .expect("render")
    }
}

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
    let mut s = Scene {
        world: World::new(),
        ids: DeterministicIdGen::new(7),
        assets: MemoryAssets::default(),
    };
    let (grey, black) = (diffuse(0.6, 1.0), diffuse(0.0, 1.0));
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
            let (face, name) = match axis == 2 && !positive {
                true => (&black, "black"),
                false => (&grey, "grey"),
            };
            s.place("cube", face, name, at, Quat::IDENTITY, scale);
        }
    }
    let lamp = PointLight {
        intensity_lumens: 150.0,
        range: 20.0,
        ..Default::default()
    };
    s.spawn(Vec3::new(0.0, 2.6, 1.0), Quat::IDENTITY, lamp);
    let lens = Camera {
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
    };
    let look = Quat::from_rotation_arc(Vec3::NEG_Z, (TARGET - EYE).normalize());
    s.spawn(EYE, look, lens);
    s
}

/// The room in homogeneous fog.
fn foggy_room() -> Scene {
    let mut s = room();
    let fog = Fog {
        density: 0.15,
        albedo: [0.9; 3],
        anisotropy: 0.3,
        ..Fog::default()
    };
    let id = s.world.spawn(&mut s.ids).unwrap();
    s.world.insert(id, fog).unwrap();
    s
}

/// The room with a translucent panel (`ALPHA`, albedo 0.8) standing across it, facing the camera,
/// in front of the black far wall.
fn panel_room() -> Scene {
    let mut s = room();
    let facing = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    s.place(
        "plane",
        &diffuse(0.8, ALPHA),
        "panel",
        PANEL,
        facing,
        Vec3::splat(1.6),
    );
    s
}

/// A renderer on the test device and whether it traces in hardware, or None (skip).
fn renderer() -> Option<(Renderer, bool)> {
    let backend = concordia_rhi_select::choose_from_env(Default::default()).expect("a backend");
    let device = match concordia_rhi_select::new_headless(backend) {
        Ok(device) => Arc::<dyn concordia_rhi::Device>::from(device),
        Err(concordia_rhi::RhiError::NoDevice { reason }) => {
            let required = concordia_testkit::device_required(backend);
            assert!(
                !required,
                "a {backend} device is required but missing: {reason}"
            );
            return None;
        }
        Err(other) => panic!("unexpected device error: {other}"),
    };
    let caps = device.caps();
    let hardware = caps.ray_tracing && caps.hw_ray_tracing;
    let compiler = concordia_testkit::shaders::shader_compiler();
    Some((
        Renderer::new(device, Box::new(compiler)).expect("a renderer"),
        hardware,
    ))
}

fn srgb_to_linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// The mean linear colour of `image` over rows `ys` and columns `xs`.
fn mean(image: &Image, ys: std::ops::Range<u32>, xs: std::ops::Range<u32>) -> Vec3 {
    let mut sum = Vec3::ZERO;
    let mut n = 0.0;
    for y in ys {
        for x in xs.clone() {
            let i = ((y * image.width + x) * 4) as usize;
            let p = &image.rgba[i..i + 3];
            sum += Vec3::new(
                srgb_to_linear(p[0]),
                srgb_to_linear(p[1]),
                srgb_to_linear(p[2]),
            );
            n += 1.0;
        }
    }
    sum / n
}

/// The path tracer's indirect light (CPU, every bounce up to 6), 8-bit.
fn traced_indirect(s: &mut Scene, spp: u32) -> Image {
    use concordia_pathtrace::{Backend, LightPaths, Settings, View, render, scene_from_world};
    let scene = scene_from_world(&s.world, &mut s.assets, &View::Camera(None)).unwrap();
    let settings = Settings {
        width: SIZE,
        height: SIZE,
        spp,
        seed: 5,
        max_bounces: 6,
        threads: None,
        firefly_cap: None,
        light: LightPaths::Indirect,
    };
    let hdr = render(&scene, &settings, &Backend::Cpu).unwrap();
    Image {
        width: SIZE,
        height: SIZE,
        rgba: hdr.to_rgba8(Tonemap::Linear),
    }
}

/// The renderer's indirect light (`gi_only`) of `s` with GI `technique` (the device's default
/// tier), after GI settles.
fn rendered_indirect(r: &mut Renderer, s: &mut Scene, technique: GiTechnique) -> Image {
    r.set_gi(Gi {
        technique,
        ..Gi::default()
    })
    .unwrap();
    let mut image = s.render(r, ViewMode::gi_only);
    for _ in 1..FRAMES {
        image = s.render(r, ViewMode::gi_only);
    }
    image
}

/// How far `got` is from `want`, relative to the brighter (at least `floor`), in the worst channel.
fn error(got: Vec3, want: Vec3, floor: f32) -> f32 {
    let scale = got.max_element().max(want.max_element()).max(floor);
    (got - want).abs().max_element() / scale
}

/// Each case's value against `bar` in the gaps file, with its known gap on this tracing path;
/// fails with every case that fails.
fn judge(bar: &str, hardware: bool, values: &[(String, f32)]) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("golden/m4_reference/m9_volume_gaps.ron");
    let gaps =
        concordia_tests::known_gap::GateGaps::from_text(&std::fs::read_to_string(path).unwrap())
            .unwrap();
    let b = gaps.bar(bar).unwrap();
    let failed: Vec<String> = values
        .iter()
        .filter_map(|(name, value)| {
            let gap = b.gaps(hardware).get(name);
            match concordia_tests::known_gap::judge(name, *value, b.limit, gap, gaps.margin) {
                Ok(note) => {
                    println!("{bar} {note}");
                    None
                }
                Err(e) => Some(e),
            }
        })
        .collect();
    assert!(failed.is_empty(), "{bar}: {failed:#?}");
}

const TECHNIQUES: [(GiTechnique, &str); 2] = [
    (GiTechnique::photon, "photon"),
    (GiTechnique::probes, "probes"),
];

/// Fog lit by bounce light: the point light's room lights the fog off its walls (a path-traced
/// indirect render keeps that light and leaves out the light's own single scattering). In front
/// of the black far wall the fog's scattered light is all the camera sees; with Photon (its
/// radiance cache) and with probe GI (its probes) the volume brings it. Bars: the band's mean
/// within 15% of the path tracer (`fog_bounce`), each 8 × 8 block within 25% (`fog_bounce_blocks`).
#[test]
fn fog_is_lit_by_bounce_light() {
    let Some((mut r, hardware)) = renderer() else {
        return;
    };
    let mut s = foggy_room();
    let reference = traced_indirect(&mut s, 1024);
    let want = mean(&reference, BAND_ROWS, BAND_COLS);
    assert!(
        want.min_element() > 0.02,
        "the fog is lit by bounce light: {want}"
    );
    let (mut means, mut blocks) = (Vec::new(), Vec::new());
    for (technique, name) in TECHNIQUES {
        let image = rendered_indirect(&mut r, &mut s, technique);
        let got = mean(&image, BAND_ROWS, BAND_COLS);
        let mut worst = 0.0f32;
        for by in BAND_ROWS.step_by(8) {
            for bx in BAND_COLS.step_by(8) {
                let (g, w) = (
                    mean(&image, by..by + 8, bx..bx + 8),
                    mean(&reference, by..by + 8, bx..bx + 8),
                );
                worst = worst.max(error(g, w, 0.02));
            }
        }
        println!("{name}: fog over the black wall {got} vs traced {want}; worst block {worst}");
        means.push((name.to_owned(), error(got, want, 0.0)));
        blocks.push((name.to_owned(), worst));
    }
    judge("fog_bounce", hardware, &means);
    judge("fog_bounce_blocks", hardware, &blocks);
}

/// A translucent surface receives GI: a blended panel lit only by the room's bounce light (indirect
/// light; the black wall behind it adds nothing) shows α × its indirect diffuse light. Photon's
/// gather holds the opaque surface behind it, so the panel reads the volume; probe GI lights it
/// per pixel as before. Bar: the panel's inside within 15% of the path tracer (`translucent_gi`).
#[test]
fn translucent_surface_receives_gi_from_the_volume() {
    let Some((mut r, hardware)) = renderer() else {
        return;
    };
    let mut s = panel_room();
    let reference = traced_indirect(&mut s, 512);
    let want = mean(&reference, PANEL_PX, PANEL_PX);
    assert!(
        want.min_element() > 0.02,
        "the panel is lit by bounce light: {want}"
    );
    let mut values = Vec::new();
    for (technique, name) in TECHNIQUES {
        let image = rendered_indirect(&mut r, &mut s, technique);
        let got = mean(&image, PANEL_PX, PANEL_PX);
        println!("{name}: the panel {got} vs traced {want}");
        values.push((name.to_owned(), error(got, want, 0.0)));
    }
    judge("translucent_gi", hardware, &values);
}

/// The room with a sprite effect where the panel stands: one 1.6 m particle of coverage `ALPHA`
/// in a material of albedo 0.8, facing the camera as the panel does (M11 11.8.2).
fn sprite_room(lighting: &str, blend: &str) -> Scene {
    let mut s = room();
    let material = s.assets.insert_material("sprite", diffuse(0.8, 1.0));
    let text = format!(
        r#"Effect(version: 1, emitters: {{ "e": (capacity: 1, sim_space: Local,
            bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)),
            spawn: [Burst(at: 0.0, count: 1)],
            spawn_stack: [(module: "builtin:vfx-module/init_lifetime", args: {{ "shortest": Lit(F32(1000.0)), "longest": Lit(F32(1000.0)) }})],
            update_stack: [
                (module: "builtin:vfx-module/size_over_life", args: {{ "start": Lit(Float2((1.6, 1.6))), "end": Lit(Float2((1.6, 1.6))) }}),
                (module: "builtin:vfx-module/color_over_life", args: {{ "start": Lit(Float4((1.0, 1.0, 1.0, {ALPHA:?}))), "end": Lit(Float4((1.0, 1.0, 1.0, {ALPHA:?}))) }}),
            ],
            renderers: [Sprite(material: "{material}", blend: {blend}, lighting: {lighting}, facing: Camera, sort: None)]) }})"#
    );
    let effect = concordia_sparx::read_effect(&text).unwrap_or_else(|e| panic!("{e:#?}"));
    let effect = s
        .assets
        .insert_effect(&format!("{lighting}_{blend}"), effect);
    let id = s.world.spawn(&mut s.ids).unwrap();
    let t = Transform {
        translation: PANEL,
        ..Transform::default()
    };
    s.world.insert(id, t).unwrap();
    let play = concordia_sparx::engine::VfxEffect {
        effect,
        playing: true,
        prewarm: true,
        params: Default::default(),
        seed: Some(3),
        cull: concordia_sparx::engine::EffectCull::Simulate,
        finish: Default::default(),
    };
    s.world.insert(id, play).unwrap();
    s.world
        .insert(id, concordia_sparx::engine::VfxRuntime::default())
        .unwrap();
    s
}

/// One particle step, so the sprite's burst spawns on the next frame.
fn spawn_step(r: &mut Renderer) {
    let step = concordia_sparx::engine::ParticleStep {
        step: 1,
        tick: 1,
        dt: 1.0 / 60.0,
    };
    r.queue_particle_steps(&[step], 4);
}

/// A lit sprite receives bounce light from the volume (V6): in the room lit only by the point
/// light's bounces, a lit sprite where 9.8b1's panel stands shows the path tracer's indirect light
/// on that panel (α × its indirect diffuse light), with Photon (the lighting volume) and with
/// probe GI (its probes). Bar: within 15% (`lit_sprite_gi`).
#[test]
fn lit_sprite_receives_bounce_light_from_the_volume() {
    let Some((mut r, hardware)) = renderer() else {
        return;
    };
    let reference = traced_indirect(&mut panel_room(), 512);
    let want = mean(&reference, PANEL_PX, PANEL_PX);
    assert!(
        want.min_element() > 0.02,
        "the panel is lit by bounce light: {want}"
    );
    let mut values = Vec::new();
    for (technique, name) in TECHNIQUES {
        let mut s = sprite_room("Lit", "PremultipliedAlpha");
        spawn_step(&mut r);
        let image = rendered_indirect(&mut r, &mut s, technique);
        let got = mean(&image, PANEL_PX, PANEL_PX);
        println!("{name}: the lit sprite {got} vs the traced panel {want}");
        values.push((name.to_owned(), error(got, want, 0.0)));
    }
    judge("lit_sprite_gi", hardware, &values);
}

/// Unlit and additive emitters take no light from the volume: over the black far wall, the
/// `gi_only` view shows an unlit sprite and a lit additive one black, while a lit
/// premultiplied one shows its bounce light (Photon).
#[test]
fn unlit_and_additive_emitters_ignore_the_volume() {
    let Some((mut r, _)) = renderer() else {
        return;
    };
    let mut shown = |lighting: &str, blend: &str| {
        let mut s = sprite_room(lighting, blend);
        spawn_step(&mut r);
        let image = rendered_indirect(&mut r, &mut s, GiTechnique::photon);
        mean(&image, PANEL_PX, PANEL_PX).max_element()
    };
    let unlit = shown("Unlit", "PremultipliedAlpha");
    let additive = shown("Lit", "Additive");
    let lit = shown("Lit", "PremultipliedAlpha");
    println!("gi_only over the black wall: unlit {unlit}, lit additive {additive}, lit {lit}");
    assert!(
        unlit < 0.003,
        "an unlit sprite takes no indirect light: {unlit}"
    );
    assert!(
        additive < 0.003,
        "an additive sprite takes no indirect light: {additive}"
    );
    assert!(lit > 0.02, "a lit sprite does: {lit}");
}
