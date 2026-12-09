//! Translucent and coloured shadows (M10 10.3, ADR-0221): blended casters write a transmittance
//! layer beside each shadow map (VSM pages, CSM cascades) and receivers take the light it lets
//! through (hue × (1 − alpha) per caster, multiplied); cut-out casters shadow only where they are
//! solid; a light gets a layer only when a blended caster is in its range. Every case runs on VSM
//! and on CSM (VSM masked off), local lights on VSM only (CSM shadows the sun alone).

mod common;

use common::{Scene, device, flip, renderer, renderer_masked};
use concordia_assets::{AlphaMode, Material, MeshRenderer, Slab, TextureData, TextureFormat};
use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_render::vsm::ShadowTechnique;
use concordia_render::{
    Camera, DirectionalLight, Image, Msaa, Projection, Renderer, SpotLight, Tonemap, ViewMode,
};

const SIZE: u32 = 128;
/// The shadow's centre on the floor (the camera looks straight down at it).
const SHADOW_X: f32 = 3.0;
/// The sun's travel: the panel at height 2 shadows the floor 3 m along +X.
const SUN: Vec3 = Vec3::new(1.5, -1.0, 0.0);
/// Pixels well inside the shadow of a 1.6 m panel (±8 px around the image centre).
const INSIDE: (u32, u32, u32, u32) = (56, 56, 72, 72);

/// A slab of `color` and `alpha` under `mode`.
fn slab(color: [f32; 3], alpha: f32, mode: AlphaMode) -> Material {
    let mut m = Material::from_slab(Slab {
        base_color: [color[0], color[1], color[2], alpha],
        roughness: 0.8,
        ..Slab::default()
    });
    m.alpha_mode = mode;
    m.cull = concordia_assets::FaceCull::Disabled;
    m
}

/// A blended slab.
fn glass(color: [f32; 3], alpha: f32) -> Material {
    slab(color, alpha, AlphaMode::Blend)
}

/// A camera with exposure 1 (pixels are radiance before tone mapping), Linear.
fn camera() -> Camera {
    Camera {
        projection: Projection::Perspective {
            fov_y: 0.6,
            near: 0.1,
            far: 100.0,
        },
        msaa: Msaa::Off,
        exposure_ev100: (1.0f32 / 1.2).log2(),
        tonemap: Tonemap::Linear,
        clear: [0.0, 0.0, 0.0, 1.0],
        ..Camera::reference()
    }
}

/// A white floor seen from straight above `SHADOW_X`, the panels (height and x, material) held
/// out of view, lit by the sun (when `sun`) along `SUN`.
fn floor_scene(panels: &[(f32, f32, Material)], sun: bool) -> Scene {
    let mut s = Scene::new();
    let floor = s.material("floor", slab([0.8; 3], 1.0, AlphaMode::Opaque));
    s.mesh(
        "plane",
        floor,
        Vec3::ZERO,
        Quat::IDENTITY,
        Vec3::splat(14.0),
    );
    for (i, (height, x, material)) in panels.iter().enumerate() {
        let m = s.material(&format!("panel{i}"), material.clone());
        s.mesh(
            "plane",
            m,
            Vec3::new(*x, *height, 0.0),
            Quat::IDENTITY,
            Vec3::splat(1.6),
        );
    }
    if sun {
        let rotation = Quat::from_rotation_arc(Vec3::NEG_Z, SUN.normalize());
        let id = s.entity(Vec3::ZERO, rotation, Vec3::ONE);
        s.world
            .insert(
                id,
                DirectionalLight {
                    illuminance_lux: 3.0,
                    shadows: Some(Default::default()),
                    ..Default::default()
                },
            )
            .unwrap();
    }
    s.camera(
        Vec3::new(SHADOW_X, 8.0, 0.3),
        Vec3::new(SHADOW_X, 0.0, 0.0),
        camera(),
    );
    s
}

/// A shadowed spot light at (−3, 4, 0) aimed through the panel at (0, 2, 0) toward the floor at
/// `SHADOW_X` (its shadow falls where the sun's does).
fn add_spot(s: &mut Scene) -> EntityId {
    let dir = Vec3::new(SHADOW_X + 3.0, -4.0, 0.0).normalize();
    let id = s.entity(
        Vec3::new(-3.0, 4.0, 0.0),
        Quat::from_rotation_arc(Vec3::NEG_Z, dir),
        Vec3::ONE,
    );
    s.world
        .insert(
            id,
            SpotLight {
                intensity_lumens: 600.0,
                range: 20.0,
                inner_angle: 0.4,
                outer_angle: 0.7,
                shadows: Some(Default::default()),
                ..Default::default()
            },
        )
        .unwrap();
    id
}

/// Every mesh entity of `s` but the floor (the panels, in spawn order).
fn panels_of(s: &Scene) -> Vec<EntityId> {
    s.world
        .entity_ids_sorted()
        .into_iter()
        .filter(|&e| s.world.get::<MeshRenderer>(e).is_some())
        .skip(1)
        .collect()
}

/// `s` with its panels casting no shadow (the unshadowed reference).
fn without_panel_shadows(mut s: Scene) -> Scene {
    for e in panels_of(&s) {
        let mut m = s.world.get::<MeshRenderer>(e).unwrap().clone();
        m.cast_shadows = false;
        s.world.insert(e, m).unwrap();
    }
    s
}

fn srgb_to_linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Mean linear colour over a pixel rectangle.
fn mean(image: &Image, (x0, y0, x1, y1): (u32, u32, u32, u32)) -> Vec3 {
    let mut sum = Vec3::ZERO;
    for y in y0..y1 {
        for x in x0..x1 {
            let p = common::pixel(image, x, y);
            sum += Vec3::new(
                srgb_to_linear(p[0]),
                srgb_to_linear(p[1]),
                srgb_to_linear(p[2]),
            );
        }
    }
    sum / ((x1 - x0) * (y1 - y0)) as f32
}

/// The two renderers: VSM (the device's default) and CSM (VSM masked off), each with its name.
fn renderers() -> Vec<(ShadowTechnique, Renderer)> {
    [ShadowTechnique::vsm, ShadowTechnique::csm]
        .into_iter()
        .filter_map(|t| renderer_for(t).map(|r| (t, r)))
        .collect()
}

/// A renderer shadowing with `technique` (CSM: VSM masked off).
fn renderer_for(technique: ShadowTechnique) -> Option<Renderer> {
    match technique {
        ShadowTechnique::vsm => renderer().map(|mut r| {
            r.set_shadows(ShadowTechnique::vsm);
            r
        }),
        ShadowTechnique::csm => renderer_masked(&concordia_rhi::CapsMask {
            fragment_atomics: true,
            ..Default::default()
        }),
    }
}

/// The light `make`'s panels let through to the floor in `region`: the image with them casting
/// over the image without (same light, same pixels), per channel; also checks the technique ran.
fn through(
    technique: ShadowTechnique,
    r: &mut Renderer,
    make: &dyn Fn() -> Scene,
    region: (u32, u32, u32, u32),
) -> Vec3 {
    let shadowed = make().render(r, SIZE, SIZE);
    assert_eq!(r.stats().shadows.technique, technique, "the technique ran");
    let open = without_panel_shadows(make()).render(r, SIZE, SIZE);
    let lit = mean(&open, region);
    assert!(
        lit.min_element() > 0.05,
        "{technique:?}: the floor is lit: {lit}"
    );
    mean(&shadowed, region) / lit
}

/// Asserts `got` within `tolerance` of `want` per channel.
fn assert_close(what: &str, got: Vec3, want: Vec3, tolerance: f32) {
    eprintln!("{what}: {got} (want {want})");
    assert!(
        (got - want).abs().max_element() <= tolerance,
        "{what}: {got}, want {want} ± {tolerance}"
    );
}

/// A white panel of alpha 0.5 lets half the sun (VSM and CSM) and half a spot light (VSM) through.
#[test]
fn half_transparent_panel_lets_half_the_light_through() {
    for (technique, mut r) in renderers() {
        let sun = || floor_scene(&[(2.0, 0.0, glass([1.0; 3], 0.5))], true);
        let got = through(technique, &mut r, &sun, INSIDE);
        assert_close(&format!("{technique:?} sun"), got, Vec3::splat(0.5), 0.02);
        if technique == ShadowTechnique::vsm {
            let spot = || {
                let mut s = floor_scene(&[(2.0, 0.0, glass([1.0; 3], 0.5))], false);
                add_spot(&mut s);
                s
            };
            let got = through(technique, &mut r, &spot, INSIDE);
            assert_close("vsm spot", got, Vec3::splat(0.5), 0.02);
        }
    }
}

/// Two panels on the sun's line multiply: 0.5 × 0.4 grey, and red over blue glass per channel.
#[test]
fn stacked_translucent_casters_multiply() {
    let red = [0.9, 0.3, 0.1];
    let blue = [0.2, 0.4, 0.8];
    let want_tinted = concordia_material::blended_transmittance(Vec3::from_array(red), 0.3)
        * concordia_material::blended_transmittance(Vec3::from_array(blue), 0.4);
    for (technique, mut r) in renderers() {
        // The lower panel sits on the sun's line through the upper one's centre.
        let grey = || {
            floor_scene(
                &[
                    (2.0, 0.0, glass([1.0; 3], 0.5)),
                    (1.6, 0.6, glass([0.5; 3], 0.6)),
                ],
                true,
            )
        };
        let got = through(technique, &mut r, &grey, INSIDE);
        assert_close(&format!("{technique:?} grey"), got, Vec3::splat(0.2), 0.02);
        let tinted = || {
            floor_scene(
                &[(2.0, 0.0, glass(red, 0.3)), (1.6, 0.6, glass(blue, 0.4))],
                true,
            )
        };
        let got = through(technique, &mut r, &tinted, INSIDE);
        assert_close(&format!("{technique:?} tinted"), got, want_tinted, 0.02);
    }
}

/// The path tracer's image of `s`, direct light only, tone mapped as the renderer does.
fn traced(s: &mut Scene) -> Image {
    let device = device().expect("checked by the caller");
    let compiler = concordia_testkit::shaders::shader_compiler();
    let backend = concordia_pathtrace::Backend::auto(Some((device, std::sync::Arc::new(compiler))));
    let view = concordia_pathtrace::View::Camera(None);
    let scene = concordia_pathtrace::scene_from_world(&s.world, &mut s.assets, &view).unwrap();
    let settings = concordia_pathtrace::Settings {
        width: SIZE,
        height: SIZE,
        spp: 256,
        seed: 5,
        max_bounces: 1,
        threads: None,
        firefly_cap: None,
        light: concordia_pathtrace::LightPaths::All,
    };
    let hdr = concordia_pathtrace::render(&scene, &settings, &backend).unwrap();
    Image {
        width: SIZE,
        height: SIZE,
        rgba: hdr.to_rgba8(Tonemap::Linear),
    }
}

/// Tinted glass (red, alpha 0.4) casts a red shadow the path tracer agrees with (direct light only):
/// FLIP within 0.01 of an opaque panel's (the shadow's edges are the opaque shadow's, so that is
/// the bar), and the shadow's colour within 3% per channel of the traced one.
#[test]
fn tinted_glass_casts_a_coloured_shadow_matching_the_path_tracer() {
    if device().is_none() {
        return;
    }
    let make = || floor_scene(&[(2.0, 0.0, glass([0.9, 0.3, 0.1], 0.4))], true);
    let reference = traced(&mut make());
    let bare = || {
        floor_scene(
            &[(2.0, 0.0, slab([0.9, 0.3, 0.1], 1.0, AlphaMode::Opaque))],
            true,
        )
    };
    let bare_reference = traced(&mut bare());
    let open_reference = traced(&mut floor_scene(&[], true));
    let want = mean(&reference, INSIDE);
    let traced_through = want / mean(&open_reference, INSIDE);
    eprintln!("traced: shadow {want}, through {traced_through}");
    for (technique, mut r) in renderers() {
        let image = make().render(&mut r, SIZE, SIZE);
        let bare = bare().render(&mut r, SIZE, SIZE);
        let (with, without) = (flip(&reference, &image), flip(&bare_reference, &bare));
        let got = mean(&image, INSIDE);
        eprintln!(
            "{technique:?}: FLIP {:.4} (p99 {:.4}), opaque panel {:.4}; shadow {got} vs traced {want}",
            with.mean, with.p99, without.mean
        );
        assert!(
            with.mean <= without.mean + 0.01,
            "{technique:?}: the coloured shadow's FLIP {} over the opaque one's {}",
            with.mean,
            without.mean
        );
        assert!(
            got.x > 3.0 * got.y && got.y > got.z,
            "{technique:?}: the shadow is red: {got}"
        );
        assert_close(
            &format!("{technique:?} shadow"),
            got,
            want,
            0.03 * want.max_element() + 0.004,
        );
    }
}

/// A masked panel whose base texture is a 2 × 2 checker of alpha 0 and 1 (cutoff 0.5): solid in
/// two diagonal quadrants.
fn checker_panel(s: &mut Scene) -> Material {
    let texels: Vec<u8> = (0..8 * 8)
        .flat_map(|i| {
            let (x, y) = (i % 8, i / 8);
            let solid = (x < 4) != (y < 4);
            [255, 255, 255, if solid { 255 } else { 0 }]
        })
        .collect();
    let t = s.assets.insert_texture(
        "checker",
        TextureData {
            width: 8,
            height: 8,
            format: TextureFormat::Rgba8Srgb,
            mips: vec![texels],
        },
    );
    let mut m = Material::from_slab(Slab {
        base_color: [0.7, 0.7, 0.7, 1.0],
        base_color_texture: Some(t),
        roughness: 0.8,
        ..Slab::default()
    });
    m.alpha_mode = AlphaMode::Mask { cutoff: 0.5 };
    m.cull = concordia_assets::FaceCull::Disabled;
    m
}

/// The floor with `panel` (made in the scene) at height 2 over the origin, at sim time `time`.
fn panel_scene(panel: &dyn Fn(&mut Scene) -> Material, time: f64) -> Scene {
    let mut s = floor_scene(&[], true);
    let m = panel(&mut s);
    let m = s.material("cutout", m);
    s.mesh(
        "plane",
        m,
        Vec3::new(0.0, 2.0, 0.0),
        Quat::IDENTITY,
        Vec3::splat(1.6),
    );
    s.world.insert_resource(concordia_terra::SimClock {
        time,
        ..concordia_terra::SimClock::new(concordia_core::time::TickRate::HZ_60)
    });
    s
}

/// The panel's quadrants' shadows on the floor: centres ±0.4 m from the shadow's centre, about
/// 10 px, in the order (−,−), (+,+), (−,+), (+,−) (diagonal pairs).
const QUADRANTS: [(i32, i32); 4] = [(-1, -1), (1, 1), (-1, 1), (1, -1)];

fn quadrant((dx, dy): (i32, i32)) -> (u32, u32, u32, u32) {
    let (cx, cy) = ((64 + dx * 10) as u32, (64 + dy * 10) as u32);
    (cx - 3, cy - 3, cx + 3, cy + 3)
}

/// A masked panel whose texture is cut out in two diagonal quadrants (a 2 × 2 checker of alpha 0
/// and 1, cutoff 0.5) shadows the floor only under its solid quadrants.
#[test]
fn alpha_cutout_casters_shadow_their_cutout() {
    let make = || panel_scene(&checker_panel, 0.0);
    for (technique, mut r) in renderers() {
        let q = QUADRANTS.map(|d| through(technique, &mut r, &make, quadrant(d)).y);
        eprintln!("{technique:?}: quadrants (diagonal pairs) {q:?}");
        let (a, b) = ((q[0], q[1]), (q[2], q[3]));
        let lit = |p: (f32, f32)| p.0 > 0.95 && p.1 > 0.95;
        let dark = |p: (f32, f32)| p.0 < 0.05 && p.1 < 0.05;
        assert!(
            (lit(a) && dark(b)) || (dark(a) && lit(b)),
            "{technique:?}: one diagonal lit, the other shadowed: {q:?}"
        );
    }
}

/// A masked slab cut by a shader graph (ADR-0386): a 2 × 2 checker on its UVs drives its base
/// colour (alpha 0 or 1), panned along U by `speed` UV per second of sim time.
fn graph_panel(speed: f32) -> Material {
    let mut m = concordia_assets::read_material(&format!(
        r#"(
        nodes: {{ "surface": Slab((roughness: 0.8)) }},
        root: "surface",
        alpha_mode: Mask(cutoff: 0.5),
        double_sided: true,
        shader: (
            nodes: {{
                "pan": (op: "uv.pan", inputs: {{"speed": Value(Vec2(({speed:?}, 0.0)))}}),
                "cells": (op: "pattern.checker", inputs: {{"uv": Link("pan", "out"), "scale": Value(Float(2.0))}}),
            }},
            drives: {{ "surface.base_color": Link("cells", "out") }},
        ),
    )"#
    ))
    .unwrap();
    m.cull = concordia_assets::FaceCull::Disabled;
    m
}

/// The light `make`'s panel lets through to each quadrant (`QUADRANTS`, green), rendered in
/// order on one renderer (cached shadows kept between frames) over one unshadowed image.
fn quadrants_over_frames(
    technique: ShadowTechnique,
    r: &mut Renderer,
    frames: Vec<Scene>,
) -> Vec<[f32; 4]> {
    let open = without_panel_shadows(panel_scene(&|_| graph_panel(0.0), 0.0)).render(r, SIZE, SIZE);
    frames
        .into_iter()
        .map(|mut s| {
            let shadowed = s.render(r, SIZE, SIZE);
            assert_eq!(r.stats().shadows.technique, technique, "the technique ran");
            QUADRANTS.map(|d| mean(&shadowed, quadrant(d)).y / mean(&open, quadrant(d)).y)
        })
        .collect()
}

/// Asserts each quadrant of `got` within 0.05 of `want`'s.
fn assert_quadrants(what: &str, got: [f32; 4], want: [f32; 4]) {
    eprintln!("{what}: {got:?} (want {want:?})");
    let off = got.iter().zip(&want).any(|(g, w)| (g - w).abs() > 0.05);
    assert!(!off, "{what}: {got:?}, want {want:?}");
}

/// A shader graph's cut-out (a checker driving alpha) shadows the floor exactly as the same
/// checker in a texture does: the caster passes run the graph's mask (VSM and CSM; ADR-0386).
#[test]
fn shader_graph_cutouts_shadow_their_holes() {
    for (technique, mut r) in renderers() {
        let texture = QUADRANTS.map(|d| {
            through(
                technique,
                &mut r,
                &|| panel_scene(&checker_panel, 0.0),
                quadrant(d),
            )
            .y
        });
        let graph = QUADRANTS.map(|d| {
            through(
                technique,
                &mut r,
                &|| panel_scene(&|_| graph_panel(0.0), 0.0),
                quadrant(d),
            )
            .y
        });
        assert_quadrants(&format!("{technique:?} graph"), graph, texture);
    }
}

/// A cut-out panned by the sim time moves its shadow: one cell (half the panel) after a second at
/// 0.5 UV/s, back after two, frame after frame on one renderer (VSM's cached pages and CSM's
/// kept maps redraw it; ADR-0386).
#[test]
fn a_time_driven_cutout_moves_its_shadow() {
    for (technique, mut r) in renderers() {
        let still = QUADRANTS.map(|d| {
            through(
                technique,
                &mut r,
                &|| panel_scene(&checker_panel, 0.0),
                quadrant(d),
            )
            .y
        });
        let swapped = [still[2], still[3], still[0], still[1]];
        let frames: Vec<Scene> = [0.0, 1.0, 1.0, 2.0]
            .iter()
            .map(|&t| panel_scene(&|_| graph_panel(0.5), t))
            .collect();
        let got = quadrants_over_frames(technique, &mut r, frames);
        for (t, (got, want)) in [0.0, 1.0, 1.0, 2.0]
            .iter()
            .zip(got.into_iter().zip([still, swapped, swapped, still]))
        {
            assert_quadrants(&format!("{technique:?} at {t} s"), got, want);
        }
    }
}

/// A blended panel whose graph drives its colour and alpha casts the shadow of the same colour
/// and alpha as factors: the blended casters' layer runs the graph's tint (VSM and CSM).
#[test]
fn driven_glass_tints_its_shadow_like_its_factors() {
    let driven = || {
        let mut m = concordia_assets::read_material(
            r#"(
            nodes: { "surface": Slab((roughness: 0.8)) },
            root: "surface",
            alpha_mode: Blend,
            double_sided: true,
            shader: (
                nodes: { "c": (op: "const.color", inputs: {"value": Value(Vec4((1.0, 0.3, 0.2, 0.4)))}) },
                drives: { "surface.base_color": Link("c", "out") },
            ),
        )"#,
        )
        .unwrap();
        m.cull = concordia_assets::FaceCull::Disabled;
        m
    };
    for (technique, mut r) in renderers() {
        let factors = through(
            technique,
            &mut r,
            &|| floor_scene(&[(2.0, 0.0, glass([1.0, 0.3, 0.2], 0.4))], true),
            INSIDE,
        );
        let graph = through(
            technique,
            &mut r,
            &|| floor_scene(&[(2.0, 0.0, driven())], true),
            INSIDE,
        );
        assert_close(&format!("{technique:?} driven glass"), graph, factors, 0.02);
    }
}

/// Q3: a light gets a transmittance layer only when a blended caster is in its range, counted in
/// `render.stats.shadows`: none without glass; with a panel, the sun and the spot light reaching
/// it (VSM; the sun alone under CSM), not a spot light far away.
#[test]
fn lights_without_blended_casters_allocate_no_layer() {
    for (technique, mut r) in renderers() {
        let scene = |glass_panel: bool| {
            let material = match glass_panel {
                true => glass([1.0; 3], 0.5),
                false => slab([1.0; 3], 1.0, AlphaMode::Opaque),
            };
            let mut s = floor_scene(&[(2.0, 0.0, material)], true);
            add_spot(&mut s);
            // A second spot light, 30 m away with a 5 m range: no caster of the panel's in reach.
            let far = s.entity(
                Vec3::new(30.0, 3.0, 0.0),
                Quat::from_rotation_arc(Vec3::NEG_Z, Vec3::NEG_Y),
                Vec3::ONE,
            );
            s.world
                .insert(
                    far,
                    SpotLight {
                        intensity_lumens: 100.0,
                        range: 5.0,
                        shadows: Some(Default::default()),
                        ..Default::default()
                    },
                )
                .unwrap();
            s
        };
        scene(false).render(&mut r, SIZE, SIZE);
        let none = r.stats().shadows;
        assert_eq!(none.transmittance_layers, 0, "{technique:?}: {none:?}");
        scene(true).render(&mut r, SIZE, SIZE);
        let some = r.stats().shadows;
        let want = match technique {
            ShadowTechnique::vsm => 2,
            ShadowTechnique::csm => 1,
        };
        assert_eq!(
            some.transmittance_layers,
            want,
            "{technique:?}: the sun{} only: {some:?}",
            if want == 2 { " and the near spot" } else { "" }
        );
    }
}

/// Views share the VSM layer as they share the pool (M10 10.6): a view whose lights reach no
/// blended caster keeps the layer another view's kept pages hold. View 0's spot-light glass shadow
/// is still there, byte for byte, after a frame of view 1 looking away (no layer of its own).
#[test]
fn a_second_view_keeps_the_first_views_layer() {
    let Some(mut r) = renderer() else {
        return;
    };
    r.set_shadows(ShadowTechnique::vsm);
    let mut s = floor_scene(&[(2.0, 0.0, glass([1.0; 3], 0.5))], false);
    add_spot(&mut s);
    let camera = s
        .world
        .entity_ids_sorted()
        .into_iter()
        .find(|&e| s.world.get::<Camera>(e).is_some())
        .unwrap();
    let main = |s: &mut Scene, r: &mut Renderer| {
        r.select_history(0);
        s.aim(
            camera,
            Vec3::new(SHADOW_X, 8.0, 0.3),
            Vec3::new(SHADOW_X, 0.0, 0.0),
        );
        s.render(r, SIZE, SIZE)
    };
    let first = main(&mut s, &mut r);
    assert_eq!(
        r.stats().shadows.transmittance_layers,
        1,
        "the spot's layer"
    );
    r.select_history(1);
    s.aim(
        camera,
        Vec3::new(200.0, 8.0, 0.3),
        Vec3::new(200.0, 0.0, 0.0),
    );
    s.render(&mut r, SIZE, SIZE);
    assert_eq!(
        r.stats().shadows.transmittance_layers,
        0,
        "the other view's lights reach no glass"
    );
    let again = main(&mut s, &mut r);
    let st = r.stats().shadows;
    assert!(
        st.pages_cached > 0 && st.page_draws == 0,
        "view 0 draws from its kept pages: {st:?}"
    );
    assert!(
        first.rgba == again.rgba,
        "view 0's glass shadow survives the other view's frame"
    );
}

/// glTF's `alphaCutoff`: a masked fragment whose alpha is at or above the cutoff is opaque, so a
/// panel of alpha exactly 0.5 under cutoff 0.5 shadows fully (VSM and CSM; M10 10.3 mutation
/// follow-up).
#[test]
fn alpha_at_the_cutoff_casts_a_full_shadow() {
    for (technique, mut r) in renderers() {
        let make = || {
            floor_scene(
                &[(
                    2.0,
                    0.0,
                    slab([0.7; 3], 0.5, AlphaMode::Mask { cutoff: 0.5 }),
                )],
                true,
            )
        };
        let got = through(technique, &mut r, &make, INSIDE);
        assert_close(
            &format!("{technique:?} at the cutoff"),
            got,
            Vec3::ZERO,
            0.02,
        );
    }
}

/// VSM's cache keeps the transmittance layer as it keeps depth: cached frames equal uncached ones
/// byte for byte while a `Movable` box beside the glass's shadow gives its pages dynamic pages
/// (the static layer composited into them), the glass changes to a darker material over the same
/// pages (their layer cleared before it is redrawn), and the glass moves away (M10 10.3 mutation
/// follow-up).
#[test]
fn cached_layers_equal_uncached() {
    let (Some(cached), Some(uncached)) = (renderer(), renderer()) else {
        return;
    };
    let setup = |mut r: Renderer, cache: bool| {
        r.set_shadows(ShadowTechnique::vsm);
        r.set_vsm_settings(concordia_render::vsm::VsmSettings {
            cache,
            ..Default::default()
        })
        .unwrap();
        r
    };
    let (mut cached, mut uncached) = (setup(cached, true), setup(uncached, false));
    let mut s = floor_scene(&[(2.0, 0.0, glass([1.0; 3], 0.5))], true);
    let glass_id = panels_of(&s)[0];
    let boxy = s.material("box", slab([0.6; 3], 1.0, AlphaMode::Opaque));
    let mover = s.mesh(
        "cube",
        boxy,
        Vec3::new(SHADOW_X - 1.2, 0.15, 0.5),
        Quat::IDENTITY,
        Vec3::splat(0.3),
    );
    let mut m = s.world.get::<MeshRenderer>(mover).unwrap().clone();
    m.mobility = concordia_assets::Mobility::Movable;
    s.world.insert(mover, m).unwrap();
    let darker = s.material("darker glass", glass([1.0; 3], 0.8));
    for step in 0..5 {
        match step {
            3 => {
                let mut m = s.world.get::<MeshRenderer>(glass_id).unwrap().clone();
                m.material = darker.clone();
                s.world.insert(glass_id, m).unwrap();
            }
            4 => {
                let mut t = *s
                    .world
                    .get::<concordia_scene::builtin::Transform>(glass_id)
                    .unwrap();
                t.translation = Vec3::new(-20.0, 2.0, 0.0);
                s.world.insert(glass_id, t).unwrap();
            }
            _ => {}
        }
        let a = s.render(&mut cached, SIZE, SIZE);
        let stats = cached.stats().shadows;
        let b = s.render(&mut uncached, SIZE, SIZE);
        if step == 2 {
            assert!(
                stats.pages_dynamic > 0 && stats.pages_cached > 0,
                "the box's pages are dynamic over kept ones: {stats:?}"
            );
        }
        let differing = a.rgba.iter().zip(&b.rgba).filter(|(x, y)| x != y).count();
        assert_eq!(
            differing, 0,
            "step {step}: cached and uncached differ; {stats:?}"
        );
    }
}

/// Every kind of shadowed local light reads its layer: a point light (six cube faces) and a sized
/// spot light (soft shadows, `source_radius` > 0) through a half-transparent panel let half their
/// light through, like the hard spot light of `half_transparent_panel_lets_half_the_light_through`.
#[test]
fn point_and_sized_local_lights_take_the_layer() {
    let Some(mut r) = renderer() else {
        return;
    };
    r.set_shadows(ShadowTechnique::vsm);
    let point = || {
        let mut s = floor_scene(&[(2.0, 0.0, glass([1.0; 3], 0.5))], false);
        let id = s.entity(Vec3::new(-3.0, 4.0, 0.0), Quat::IDENTITY, Vec3::ONE);
        s.world
            .insert(
                id,
                concordia_render::PointLight {
                    intensity_lumens: 600.0,
                    range: 20.0,
                    shadows: Some(Default::default()),
                    ..Default::default()
                },
            )
            .unwrap();
        s
    };
    let got = through(ShadowTechnique::vsm, &mut r, &point, INSIDE);
    assert_close("vsm point", got, Vec3::splat(0.5), 0.02);
    let sized = || {
        let mut s = floor_scene(&[(2.0, 0.0, glass([1.0; 3], 0.5))], false);
        let id = add_spot(&mut s);
        let mut l = s.world.get::<SpotLight>(id).unwrap().clone();
        l.source_radius = 0.1;
        s.world.insert(id, l).unwrap();
        s
    };
    let got = through(ShadowTechnique::vsm, &mut r, &sized, INSIDE);
    assert_close("vsm sized spot", got, Vec3::splat(0.5), 0.02);
}

/// The smoke's colour and alpha (M10 10.3b): each sprite lets hue × 0.6 through.
const SMOKE: [f32; 4] = [1.0, 0.7, 0.4, 0.4];

/// Three 1.6 m smoke sprites (`SMOKE`, a white material) stacked on the sun's line to the
/// shadow's centre, which is the spot light's line too (heights 1.7, 2.0 and 2.3), above the floor
/// of `s` and shifted by `offset`; drawn with `cast_shadows` as `casts`. The emitter's bounds hold
/// the sprites whichever way they face.
fn smoky(s: Scene, casts: bool, offset: Vec3) -> Scene {
    let sprites = common::sparx::Sprites {
        count: 3,
        start: Vec3::new(0.45, 1.7, 0.0),
        step: Vec3::new(-0.45, 0.3, 0.0),
        size: [1.6, 1.6],
        even: SMOKE,
        odd: SMOKE,
        ..Default::default()
    };
    with_sprites(s, sprites, casts, offset)
}

/// `sprites` (a white material, unlit, premultiplied) played at `offset` in `s`, casting when
/// `casts`; the emitter's bounds are (−1.5, 0.8, −1)–(1.5, 3.2, 1).
fn with_sprites(mut s: Scene, sprites: common::sparx::Sprites, casts: bool, offset: Vec3) -> Scene {
    let white = s.material("smoke", slab([1.0; 3], 1.0, AlphaMode::Opaque));
    let sprites = common::sparx::Sprites {
        renderer: format!(
            "blend: PremultipliedAlpha, lighting: Unlit, facing: Camera, sort: None, \
             cast_shadows: {casts}"
        ),
        ..sprites
    };
    let effect = sprites.add_edited(&mut s, &white, "smoke", |t| {
        t.replace(
            "bounds: (min: (-20.0, -20.0, -20.0), max: (20.0, 20.0, 20.0))",
            "bounds: (min: (-1.5, 0.8, -1.0), max: (1.5, 3.2, 1.0))",
        )
    });
    common::sparx::play(&mut s, &effect, offset, common::sparx::fresh_generation());
    s
}

/// `make(casts)` rendered after one particle step.
fn render_smoke(r: &mut Renderer, make: &dyn Fn(bool) -> Scene, casts: bool) -> Image {
    common::sparx::steps(r, 1, 1);
    make(casts).render(r, SIZE, SIZE)
}

/// The light the smoke of `make` lets through to the floor's `INSIDE`: the image with it casting
/// over the image without, per channel.
fn through_smoke(
    technique: ShadowTechnique,
    r: &mut Renderer,
    make: &dyn Fn(bool) -> Scene,
) -> Vec3 {
    let shadowed = render_smoke(r, make, true);
    assert_eq!(r.stats().shadows.technique, technique, "the technique ran");
    let open = render_smoke(r, make, false);
    let lit = mean(&open, INSIDE);
    assert!(
        lit.min_element() > 0.05,
        "{technique:?}: the floor is lit: {lit}"
    );
    mean(&shadowed, INSIDE) / lit
}

/// Particles cast through the transmittance layer (M10 10.3b): a stack of three smoke sprites on
/// the light's line tints and darkens the floor by their hue × (1 − alpha), multiplied (the
/// analytic expectation: the path tracer doesn't simulate particles), under the sun on VSM and on
/// CSM and under a spot light on VSM. The same particles in another renderer cast the same
/// shadow, byte for byte (determinism).
#[test]
fn particles_cast_shadows_through_the_transmittance_layer() {
    let one = concordia_material::blended_transmittance(
        Vec3::new(SMOKE[0], SMOKE[1], SMOKE[2]),
        SMOKE[3],
    );
    let want = one * one * one;
    for (technique, mut r) in renderers() {
        let sun = |casts| smoky(floor_scene(&[], true), casts, Vec3::ZERO);
        let got = through_smoke(technique, &mut r, &sun);
        assert_close(&format!("{technique:?} sun through smoke"), got, want, 0.02);
        let again = render_smoke(&mut r, &sun, true);
        if let Some(mut other) = renderer_for(technique) {
            let theirs = render_smoke(&mut other, &sun, true);
            assert!(
                again.rgba == theirs.rgba,
                "{technique:?}: the same particles cast the same shadow in another renderer"
            );
        }
        if technique == ShadowTechnique::vsm {
            let spot = |casts| {
                let mut s = floor_scene(&[], false);
                add_spot(&mut s);
                smoky(s, casts, Vec3::ZERO)
            };
            let got = through_smoke(technique, &mut r, &spot);
            assert_close("vsm spot through smoke", got, want, 0.02);
        }
    }
}

/// Particle shadows cost nothing when off (M10 10.3b): smoke out of view whose shadow would fall
/// on the floor in view, with `cast_shadows` off, renders byte for byte as the scene without it,
/// with no layer and no particle caster; turned on, it darkens the floor (VSM and CSM).
#[test]
fn particle_shadows_off_is_bitwise_unchanged() {
    // 4 m up and 6 m back along the sun's line: out of the camera's view.
    let away = Vec3::new(-6.0, 4.0, 0.0);
    for (technique, mut r) in renderers() {
        let bare = floor_scene(&[], true).render(&mut r, SIZE, SIZE);
        let off = render_smoke(&mut r, &|c| smoky(floor_scene(&[], true), c, away), false);
        let stats = r.stats().shadows;
        assert_eq!(
            (stats.transmittance_layers, stats.particle_casters),
            (0, 0),
            "{technique:?}: {stats:?}"
        );
        assert!(
            bare.rgba == off.rgba,
            "{technique:?}: smoke that doesn't cast changes nothing"
        );
        let on = render_smoke(&mut r, &|c| smoky(floor_scene(&[], true), c, away), true);
        let ratio = mean(&on, INSIDE) / mean(&bare, INSIDE);
        assert!(
            ratio.max_element() < 0.5,
            "{technique:?}: the smoke's shadow falls in view when on: {ratio}"
        );
    }
}

/// `render.stats` counts particle shadows (M10 10.3b): one particle caster per casting instance
/// and renderer, and the layers they give their lights (the sun; on VSM the spot light in their
/// range too); none without casting particles.
#[test]
fn particle_shadow_cost_is_counted() {
    for (technique, mut r) in renderers() {
        let scene = |casts| {
            let mut s = floor_scene(&[], true);
            add_spot(&mut s);
            let s = smoky(s, casts, Vec3::ZERO);
            smoky(s, casts, Vec3::new(0.0, 0.0, 3.0))
        };
        render_smoke(&mut r, &scene, false);
        let off = r.stats().shadows;
        assert_eq!(
            (off.particle_casters, off.transmittance_layers),
            (0, 0),
            "{technique:?}: {off:?}"
        );
        render_smoke(&mut r, &scene, true);
        let on = r.stats().shadows;
        let layers = match technique {
            ShadowTechnique::vsm => 2,
            ShadowTechnique::csm => 1,
        };
        assert_eq!(
            (on.particle_casters, on.transmittance_layers),
            (2, layers),
            "{technique:?}: two casting instances, the sun's layer{}: {on:?}",
            if layers == 2 { " and the spot's" } else { "" }
        );
        if technique == ShadowTechnique::vsm {
            assert!(on.page_draws > off.page_draws, "their page draws: {on:?}");
        }
    }
}

/// VSM's cache holds particle shadows (M10 10.3b): particles draw into dynamic pages every frame,
/// so cached frames equal uncached ones byte for byte over several frames of moving smoke.
#[test]
fn cached_particle_shadows_equal_uncached() {
    let (Some(cached), Some(uncached)) = (renderer(), renderer()) else {
        return;
    };
    let setup = |mut r: Renderer, cache: bool| {
        r.set_shadows(ShadowTechnique::vsm);
        r.set_vsm_settings(concordia_render::vsm::VsmSettings {
            cache,
            ..Default::default()
        })
        .unwrap();
        r
    };
    let (mut cached, mut uncached) = (setup(cached, true), setup(uncached, false));
    let mut s = smoky(floor_scene(&[], true), true, Vec3::ZERO);
    let smoke = s
        .world
        .entity_ids_sorted()
        .into_iter()
        .find(|&e| {
            s.world
                .get::<concordia_sparx::engine::VfxEffect>(e)
                .is_some()
        })
        .unwrap();
    for step in 0..4u64 {
        let mut t = *s
            .world
            .get::<concordia_scene::builtin::Transform>(smoke)
            .unwrap();
        t.translation = Vec3::new(0.0, 0.0, 0.2 * step as f32);
        s.world.insert(smoke, t).unwrap();
        common::sparx::steps(&mut cached, step + 1, 1);
        let a = s.render(&mut cached, SIZE, SIZE);
        let stats = cached.stats().shadows;
        common::sparx::steps(&mut uncached, step + 1, 1);
        let b = s.render(&mut uncached, SIZE, SIZE);
        if step > 0 {
            assert!(
                stats.pages_dynamic > 0,
                "the smoke's pages are dynamic: {stats:?}"
            );
        }
        let differing = a.rgba.iter().zip(&b.rgba).filter(|(x, y)| x != y).count();
        assert_eq!(
            differing, 0,
            "step {step}: cached and uncached differ; {stats:?}"
        );
    }
}

/// The shadowed region of `shadowed` against `open` (pixels darker than halfway between the
/// darkest ratio and 1): its bounding box's short and long sides in pixels.
fn shadow_extent(shadowed: &Image, open: &Image) -> (f32, f32) {
    let ratio = |x, y| {
        let lit = mean(open, (x, y, x + 1, y + 1));
        (mean(shadowed, (x, y, x + 1, y + 1)) / lit.max(Vec3::splat(1e-4))).x
    };
    let (w, h) = (shadowed.width, shadowed.height);
    let darkest = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| ratio(x, y))
        .fold(1.0f32, f32::min);
    let cut = 0.5 * (1.0 + darkest);
    let (mut lo, mut hi) = ((w, h), (0, 0));
    for y in 0..h {
        for x in 0..w {
            if ratio(x, y) < cut {
                lo = (lo.0.min(x), lo.1.min(y));
                hi = (hi.0.max(x), hi.1.max(y));
            }
        }
    }
    assert!(
        hi.0 >= lo.0 && hi.1 >= lo.1,
        "no shadow (darkest {darkest})"
    );
    let (a, b) = ((hi.0 - lo.0 + 1) as f32, (hi.1 - lo.1 + 1) as f32);
    (a.min(b), a.max(b))
}

/// A casting sprite's quad faces the light (M10 10.3b mutation follow-up): a 1.6 m sprite under
/// the slanted sun (56° from straight down) shades a footprint 1.6 m across the sun and
/// 1.6 m / cos 56° = 2.88 m along it, where a quad lying flat would shade 1.6 × 1.6 m (VSM and CSM).
#[test]
fn particle_shadows_face_the_light() {
    // The camera sees 2 × 8 × tan 0.3 m across 128 pixels.
    let per_metre = SIZE as f32 / (2.0 * 8.0 * 0.3f32.tan());
    let along = 1.6 / (1.0 / SUN.length());
    for (technique, mut r) in renderers() {
        let make = |casts| {
            let sprite = common::sparx::Sprites {
                count: 1,
                start: Vec3::new(0.0, 2.0, 0.0),
                size: [1.6, 1.6],
                even: [0.5, 0.5, 0.5, 0.9],
                odd: [0.5, 0.5, 0.5, 0.9],
                ..Default::default()
            };
            with_sprites(floor_scene(&[], true), sprite, casts, Vec3::ZERO)
        };
        let shadowed = render_smoke(&mut r, &make, true);
        let open = render_smoke(&mut r, &make, false);
        let (short, long) = shadow_extent(&shadowed, &open);
        let (short, long) = (short / per_metre, long / per_metre);
        eprintln!("{technique:?}: footprint {short:.3} × {long:.3} m (want 1.6 × {along:.3})");
        assert!(
            (short - 1.6).abs() < 0.2 && (long - along).abs() < 0.3,
            "{technique:?}: footprint {short} × {long} m, want 1.6 × {along}"
        );
    }
}

/// A local light's casting sprites face that light, not the sun, in every map and mip (M10 10.3b
/// mutation follow-up): a spot light straight above a 0.8 m sprite (the sun slanted, unshadowed)
/// shades a square 0.8 × 10 / 7.5 = 1.07 m on the floor, read from the spot's finest mip (a
/// close camera, resolution bias −4). A quad facing the sun would shade 0.59 × 1.07 m.
#[test]
fn particle_shadows_face_a_local_light() {
    let Some(mut r) = renderer() else {
        return;
    };
    r.set_shadows(ShadowTechnique::vsm);
    r.set_vsm_settings(concordia_render::vsm::VsmSettings {
        resolution_bias: -4.0,
        ..Default::default()
    })
    .unwrap();
    const WIDE: u32 = 256;
    let fov = 1.2f32;
    let per_metre = WIDE as f32 / (2.0 * 1.5 * (fov / 2.0).tan());
    let make = |casts| {
        let mut s = Scene::new();
        let floor = s.material("floor", slab([0.8; 3], 1.0, AlphaMode::Opaque));
        s.mesh(
            "plane",
            floor,
            Vec3::ZERO,
            Quat::IDENTITY,
            Vec3::splat(14.0),
        );
        let sun = s.entity(
            Vec3::ZERO,
            Quat::from_rotation_arc(Vec3::NEG_Z, SUN.normalize()),
            Vec3::ONE,
        );
        s.world
            .insert(
                sun,
                DirectionalLight {
                    illuminance_lux: 0.3,
                    shadows: None,
                    ..Default::default()
                },
            )
            .unwrap();
        let spot = s.entity(
            Vec3::new(0.0, 10.0, 0.0),
            Quat::from_rotation_arc(Vec3::NEG_Z, Vec3::NEG_Y),
            Vec3::ONE,
        );
        s.world
            .insert(
                spot,
                SpotLight {
                    intensity_lumens: 3000.0,
                    range: 20.0,
                    inner_angle: 0.6,
                    outer_angle: 0.8,
                    shadows: Some(Default::default()),
                    ..Default::default()
                },
            )
            .unwrap();
        // Below the sprite, looking down: the sprite itself is out of view.
        s.camera(
            Vec3::new(0.0, 1.5, 0.01),
            Vec3::ZERO,
            Camera {
                projection: Projection::Perspective {
                    fov_y: fov,
                    near: 0.1,
                    far: 100.0,
                },
                ..camera()
            },
        );
        let sprite = common::sparx::Sprites {
            count: 1,
            start: Vec3::new(0.0, 2.5, 0.0),
            size: [0.8, 0.8],
            even: [1.0, 1.0, 1.0, 1.0],
            odd: [1.0, 1.0, 1.0, 1.0],
            ..Default::default()
        };
        with_sprites(s, sprite, casts, Vec3::ZERO)
    };
    common::sparx::steps(&mut r, 1, 1);
    let shadowed = make(true).render(&mut r, WIDE, WIDE);
    common::sparx::steps(&mut r, 1, 1);
    let open = make(false).render(&mut r, WIDE, WIDE);
    let (short, long) = shadow_extent(&shadowed, &open);
    let (short, long) = (short / per_metre, long / per_metre);
    let want = 0.8 * 10.0 / 7.5;
    eprintln!("spot: footprint {short:.3} × {long:.3} m (want {want:.3} square)");
    assert!(
        (short - want).abs() < 0.12 && (long - want).abs() < 0.12,
        "spot: footprint {short} × {long} m, want {want} square"
    );
}

/// CSM keeps no cascade from an earlier frame while particles cast (M10 10.3b mutation
/// follow-up): smoke moved away (the casters' bounds unchanged, so the cascades are too) leaves
/// the floor it shaded lit, as a frame without the smoke has it (VSM and CSM).
#[test]
fn moving_particles_redraw_their_cascade_shadows() {
    for (technique, mut r) in renderers() {
        let mut s = smoky(floor_scene(&[], true), true, Vec3::ZERO);
        let smoke = s
            .world
            .entity_ids_sorted()
            .into_iter()
            .find(|&e| {
                s.world
                    .get::<concordia_sparx::engine::VfxEffect>(e)
                    .is_some()
            })
            .unwrap();
        common::sparx::steps(&mut r, 1, 1);
        let before = s.render(&mut r, SIZE, SIZE);
        let mut t = *s
            .world
            .get::<concordia_scene::builtin::Transform>(smoke)
            .unwrap();
        t.translation = Vec3::new(0.0, 0.0, 4.0);
        s.world.insert(smoke, t).unwrap();
        common::sparx::steps(&mut r, 2, 1);
        let after = s.render(&mut r, SIZE, SIZE);
        let bare = floor_scene(&[], true).render(&mut r, SIZE, SIZE);
        let (dark, lit) = (
            mean(&before, INSIDE) / mean(&bare, INSIDE),
            mean(&after, INSIDE) / mean(&bare, INSIDE),
        );
        eprintln!("{technique:?}: under the smoke {dark}, after it moved {lit}");
        assert!(
            dark.max_element() < 0.5,
            "{technique:?}: shaded first: {dark}"
        );
        assert!(
            (lit - Vec3::ONE).abs().max_element() < 0.02,
            "{technique:?}: the floor is lit again: {lit}"
        );
    }
}

/// Particle shadows stay in their frame (M10 10.9: CSM reused cascades whose layers still held the
/// play world's smoke): a frame of the scene without its smoke (the edit world) right after one with
/// it (play) is lit as a renderer that never saw the smoke lights it, and the smoke then shades as
/// fully as ever (VSM and CSM). Glass out of view, above the smoke (so the casters' bounds and the
/// cascades are the same with and without it) and shadowing off the floor, keeps the sun's layer.
#[test]
fn particle_shadows_leave_no_trace_in_the_next_frame() {
    let one = concordia_material::blended_transmittance(
        Vec3::new(SMOKE[0], SMOKE[1], SMOKE[2]),
        SMOKE[3],
    );
    let edit = || floor_scene(&[(4.0, 6.0, glass([1.0; 3], 0.5))], true);
    let play = |casts| smoky(edit(), casts, Vec3::ZERO);
    for (technique, mut r) in renderers() {
        let Some(mut fresh) = renderer_for(technique) else {
            continue;
        };
        let never = edit().render(&mut fresh, SIZE, SIZE);
        render_smoke(&mut r, &play, true);
        let after = edit().render(&mut r, SIZE, SIZE);
        assert_eq!(r.stats().shadows.technique, technique, "the technique ran");
        let got = mean(&after, INSIDE) / mean(&never, INSIDE);
        assert_close(
            &format!("{technique:?} edit after play"),
            got,
            Vec3::ONE,
            0.01,
        );
        let got = through_smoke(technique, &mut r, &play);
        assert_close(
            &format!("{technique:?} play after edit"),
            got,
            one * one * one,
            0.02,
        );
    }
}

/// Rec. 709 luminance, as the `shadow_transmittance` view greys the lit image.
fn luma(c: Vec3) -> f32 {
    c.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

/// Pixels whose channels differ by more than one step (the image's coloured pixels).
fn coloured(image: &Image) -> usize {
    image
        .rgba
        .chunks(4)
        .filter(|p| p[0].abs_diff(p[1]) > 1 || p[1].abs_diff(p[2]) > 1)
        .count()
}

/// The `shadow_transmittance` view over the lit floor without the panels' shadows, per channel,
/// in `region`.
fn transmittance_view(
    r: &mut Renderer,
    make: &dyn Fn() -> Scene,
    region: (u32, u32, u32, u32),
) -> Vec3 {
    let view = make().render_mode(r, SIZE, SIZE, ViewMode::shadow_transmittance);
    let open = without_panel_shadows(make()).render(r, SIZE, SIZE);
    mean(&view, region) / mean(&open, region)
}

/// M10 10.8: the `shadow_transmittance` view is the lit image in grey, tinted by what the
/// transmittance layers let through to each pixel from the sun (VSM and CSM) and the shadowed
/// local lights (VSM): under red glass it is luma(T) × T of the open floor; it is grey wherever no
/// blended caster stands before a light, and grey everywhere without one.
#[test]
fn transmittance_view_shows_what_the_layers_let_through() {
    let red = [0.9, 0.3, 0.1];
    let t = concordia_material::blended_transmittance(Vec3::from_array(red), 0.4);
    let want = luma(t) * t;
    let tolerance = 0.1 * want.max_element() + 0.005;
    for (technique, mut r) in renderers() {
        let sun = || floor_scene(&[(2.0, 0.0, glass(red, 0.4))], true);
        let got = transmittance_view(&mut r, &sun, INSIDE);
        assert_close(&format!("{technique:?} sun"), got, want, tolerance);
        let view = sun().render_mode(&mut r, SIZE, SIZE, ViewMode::shadow_transmittance);
        let corner = common::pixel(&view, 4, 4);
        assert!(
            corner[0] == corner[1] && corner[1] == corner[2] && corner[0] > 20,
            "{technique:?}: grey where the glass's shadow isn't: {corner:?}"
        );
        let opaque = floor_scene(&[(2.0, 0.0, slab(red, 1.0, AlphaMode::Opaque))], true)
            .render_mode(&mut r, SIZE, SIZE, ViewMode::shadow_transmittance);
        assert_eq!(coloured(&opaque), 0, "{technique:?}: grey without glass");
        if technique == ShadowTechnique::vsm {
            let spot = || {
                let mut s = floor_scene(&[(2.0, 0.0, glass(red, 0.4))], false);
                add_spot(&mut s);
                s
            };
            let got = transmittance_view(&mut r, &spot, INSIDE);
            assert_close("vsm spot", got, want, tolerance);
        }
    }
}

/// M10 10.8's regression golden (`tests/golden/m10_views/`): the `shadow_transmittance` view of
/// red glass and grey glass whose sun shadows half overlap, lit by the sun and a shadowed spot
/// light, on the device's own path.
#[test]
fn view_modes_render_goldens() {
    let Some(mut r) = renderer() else {
        return;
    };
    let mut s = floor_scene(
        &[
            (2.0, 0.0, glass([0.9, 0.3, 0.1], 0.4)),
            (1.6, 1.2, glass([0.5; 3], 0.6)),
        ],
        true,
    );
    add_spot(&mut s);
    let image = s.render_mode(&mut r, 2 * SIZE, 2 * SIZE, ViewMode::shadow_transmittance);
    common::assert_goldens_in("m10_views", &[("shadow_transmittance", &image)]);
}

/// A shadowed spot light at (6, 4, 0) aimed at the floor at `SHADOW_X` from the side opposite
/// the sun, so a panel at (5.25, 3, 0) stands on its line and on no line of the sun's.
fn add_opposite_spot(s: &mut Scene) {
    let dir = Vec3::new(SHADOW_X - 6.0, -4.0, 0.0).normalize();
    let id = s.entity(
        Vec3::new(6.0, 4.0, 0.0),
        Quat::from_rotation_arc(Vec3::NEG_Z, dir),
        Vec3::ONE,
    );
    s.world
        .insert(
            id,
            SpotLight {
                intensity_lumens: 600.0,
                range: 20.0,
                inner_angle: 0.4,
                outer_angle: 0.7,
                shadows: Some(Default::default()),
                ..Default::default()
            },
        )
        .unwrap();
}

/// The view multiplies every light's layer: the sun through amber glass and a spot light through
/// blue glass onto the same floor show luma(lit) × T_amber × T_blue, not one light's layer alone
/// (VSM, where local lights have layers; M10 10.8 mutation follow-up).
#[test]
fn transmittance_view_multiplies_the_sun_and_local_layers() {
    let Some(mut r) = renderer() else {
        return;
    };
    r.set_shadows(ShadowTechnique::vsm);
    let (amber, blue) = ([1.0, 0.6, 0.4], [0.5, 0.8, 1.0]);
    let make = || {
        let mut s = floor_scene(
            &[(2.0, 0.0, glass(amber, 0.3)), (3.0, 5.25, glass(blue, 0.3))],
            true,
        );
        add_opposite_spot(&mut s);
        s
    };
    let view = make().render_mode(&mut r, SIZE, SIZE, ViewMode::shadow_transmittance);
    assert_eq!(
        r.stats().shadows.transmittance_layers,
        2,
        "the sun and the spot"
    );
    let lit = make().render(&mut r, SIZE, SIZE);
    let got = mean(&view, INSIDE) / luma(mean(&lit, INSIDE));
    let through = |c: [f32; 3]| concordia_material::blended_transmittance(Vec3::from_array(c), 0.3);
    let want = through(amber) * through(blue);
    assert_close("amber × blue", got, want, 0.1 * want.max_element() + 0.005);
}

/// The view is tonemapped as the lit image is: with AgX, where no blended caster stands it shows
/// the lit floor's own (grey) pixel, not the untonemapped radiance.
#[test]
fn transmittance_view_is_tonemapped_like_lit() {
    let Some(mut r) = renderer() else {
        return;
    };
    let make = || {
        let mut s = floor_scene(&[(2.0, 0.0, glass([0.9, 0.3, 0.1], 0.4))], true);
        let cam = s
            .world
            .entity_ids_sorted()
            .into_iter()
            .find(|&e| s.world.get::<Camera>(e).is_some())
            .unwrap();
        let mut c = s.world.get::<Camera>(cam).unwrap().clone();
        c.tonemap = Tonemap::AgX;
        s.world.insert(cam, c).unwrap();
        s
    };
    let lit = make().render(&mut r, SIZE, SIZE);
    let view = make().render_mode(&mut r, SIZE, SIZE, ViewMode::shadow_transmittance);
    let (l, v) = (common::pixel(&lit, 4, 4), common::pixel(&view, 4, 4));
    assert!(
        (0..3).all(|i| l[i].abs_diff(v[i]) <= 2),
        "the open floor: view {v:?}, lit {l:?}"
    );
}
