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
    m.double_sided = true;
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
        ..Camera::default()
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
    let mut out = Vec::new();
    if let Some(mut r) = renderer() {
        r.set_shadows(ShadowTechnique::vsm);
        out.push((ShadowTechnique::vsm, r));
    }
    let mask = concordia_rhi::CapsMask {
        fragment_atomics: true,
        ..Default::default()
    };
    if let Some(r) = renderer_masked(&mask) {
        out.push((ShadowTechnique::csm, r));
    }
    out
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
    let backend = concordia_pathtrace::Backend::auto(Some((device, &compiler)));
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

/// A masked panel whose texture is cut out in two diagonal quadrants (a 2 × 2 checker of alpha 0
/// and 1, cutoff 0.5) shadows the floor only under its solid quadrants.
#[test]
fn alpha_cutout_casters_shadow_their_cutout() {
    let checker = |s: &mut Scene| {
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
        m.double_sided = true;
        m
    };
    let make = || {
        let mut s = floor_scene(&[], true);
        let m = checker(&mut s);
        let m = s.material("cutout", m);
        s.mesh(
            "plane",
            m,
            Vec3::new(0.0, 2.0, 0.0),
            Quat::IDENTITY,
            Vec3::splat(1.6),
        );
        s
    };
    // The quadrants' centres: ±0.4 m from the shadow's centre, about 10 px.
    let quadrant = |dx: i32, dy: i32| {
        let (cx, cy) = ((64 + dx * 10) as u32, (64 + dy * 10) as u32);
        (cx - 3, cy - 3, cx + 3, cy + 3)
    };
    for (technique, mut r) in renderers() {
        let q = [(-1, -1), (1, 1), (-1, 1), (1, -1)]
            .map(|(dx, dy)| through(technique, &mut r, &make, quadrant(dx, dy)).y);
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
