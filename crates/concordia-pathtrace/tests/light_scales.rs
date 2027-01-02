//! Per-light strengths and a material's own fog in the path tracers (M21 21.81, following the
//! renderer's 21.78): a local light's falloff exponent, its specular, indirect and volumetric
//! scales on every backend, and the `pixel.fog` drive on the CPU oracle.

mod common;

use common::backends;
use concordia_assets::{Material, MaterialNode, Slab, read_material};
use concordia_core::math::{Mat4, Quat, Vec3};
use concordia_pathtrace::{Backend, HdrImage, SceneBuilder, Settings, render};
use concordia_render_types::{Camera, Fog, LightScales, PointLight, Projection, Tonemap};

const EYE: Vec3 = Vec3::new(0.0, 1.0, 0.0);
const WALL: f32 = 8.0;

fn slab_material(slab: Slab) -> Material {
    Material {
        nodes: [("s".to_owned(), MaterialNode::Slab(slab))].into(),
        root: "s".to_owned(),
        ..Material::default()
    }
}

fn matte() -> Material {
    slab_material(Slab {
        base_color: [0.6, 0.6, 0.6, 1.0],
        roughness: 1.0,
        ..Slab::default()
    })
}

fn metal() -> Material {
    slab_material(Slab {
        base_color: [0.9, 0.9, 0.9, 1.0],
        metallic: 1.0,
        roughness: 0.4,
        ..Slab::default()
    })
}

fn cube(b: &mut SceneBuilder) -> concordia_pathtrace::MeshId {
    match concordia_assets::Builtin::of(&"builtin:mesh/cube".parse().unwrap()) {
        Some(concordia_assets::BuiltinAsset::Mesh(m)) => b.mesh(&m).unwrap(),
        _ => panic!("the built-in cube"),
    }
}

/// A box of `material` scaled `size` at `at`.
fn place(b: &mut SceneBuilder, material: &Material, size: Vec3, at: Vec3) {
    let cube = cube(b);
    let m = b.material(material).unwrap();
    b.instance(
        cube,
        Mat4::from_scale_rotation_translation(size, Quat::IDENTITY, at),
        m,
    );
}

/// A tiny orthographic camera at `EYE` looking along −Z at a wall of `wall` `WALL` metres away.
fn wall(wall: &Material) -> SceneBuilder {
    let mut b = SceneBuilder::new();
    place(
        &mut b,
        wall,
        Vec3::new(40.0, 40.0, 1.0),
        Vec3::new(0.0, 0.0, -WALL - 0.5),
    );
    b.camera(
        Mat4::from_translation(EYE),
        &Camera {
            projection: Projection::Orthographic {
                height: 0.02,
                near: 0.0,
                far: 100.0,
            },
            exposure_ev100: (1.0f32 / 1.2).log2(),
            tonemap: Tonemap::Linear,
            ..Camera::default()
        },
    );
    b
}

fn lamp(falloff_exponent: f32, scales: LightScales) -> PointLight {
    PointLight {
        intensity_lumens: 400.0,
        range: 100.0,
        falloff_exponent,
        scales,
        ..PointLight::default()
    }
}

fn settings(spp: u32, max_bounces: u32) -> Settings {
    Settings {
        width: 4,
        height: 4,
        spp,
        seed: 9,
        max_bounces,
        threads: None,
        firefly_cap: None,
        light: concordia_pathtrace::LightPaths::All,
    }
}

fn value(image: &HdrImage) -> f32 {
    image.pixels[5][0]
}

/// The falloff exponent changes brightness by distance^-n: a lamp 3 m before the wall lights it
/// d² = 9 times brighter with an even falloff (0) than with inverse square.
#[test]
fn the_falloff_exponent_shapes_a_lights_reach_in_the_tracers() {
    let scene = |falloff: f32| {
        let mut b = wall(&matte());
        b.point_light(
            Vec3::new(0.0, 1.0, -WALL + 3.0),
            &lamp(falloff, LightScales::default()),
        );
        b.build().unwrap()
    };
    let (square, even) = (scene(2.0), scene(0.0));
    for (name, backend) in backends() {
        let sq = value(&render(&square, &settings(1, 1), &backend).unwrap());
        let ev = value(&render(&even, &settings(1, 1), &backend).unwrap());
        assert!(sq > 1e-3, "{name}: the lamp lights the wall: {sq}");
        let ratio = ev / sq;
        assert!((ratio - 9.0).abs() < 0.05, "{name}: {ev} / {sq} = {ratio}");
    }
}

/// A metal wall reflects the lamp only specularly: its specular scale scales that light
/// linearly and 0 leaves the wall dark.
#[test]
fn a_lights_specular_scale_scales_its_highlight_in_the_tracers() {
    let scene = |specular: f32| {
        let mut b = wall(&metal());
        let scales = LightScales {
            specular,
            ..LightScales::default()
        };
        b.point_light(Vec3::new(0.0, 1.0, -WALL + 3.0), &lamp(2.0, scales));
        b.build().unwrap()
    };
    for (name, backend) in backends() {
        let draw = |s: f32| value(&render(&scene(s), &settings(1, 1), &backend).unwrap());
        let (full, half, none) = (draw(1.0), draw(0.5), draw(0.0));
        assert!(full > 1e-3, "{name}: the highlight shows: {full}");
        assert!(
            (half - 0.5 * full).abs() < 1e-3 * full,
            "{name}: {half} vs {full}"
        );
        assert!(none.abs() < 1e-6, "{name}: no highlight: {none}");
    }
}

/// A wall over a floor, lit by a lamp: with the lamp's indirect scale 0, two bounces trace what
/// one does (the floor's bounce of the lamp is gone); with 1 they add that bounce.
#[test]
fn a_lights_indirect_scale_scales_its_bounced_light_in_the_tracers() {
    let scene = |indirect: f32| {
        let mut b = wall(&matte());
        place(
            &mut b,
            &matte(),
            Vec3::new(40.0, 1.0, 40.0),
            Vec3::new(0.0, -0.5, 0.0),
        );
        let scales = LightScales {
            indirect,
            ..LightScales::default()
        };
        b.point_light(Vec3::new(0.0, 2.0, -WALL + 3.0), &lamp(2.0, scales));
        b.build().unwrap()
    };
    for (name, backend) in backends() {
        let draw = |s: f32, bounces: u32| {
            value(&render(&scene(s), &settings(16, bounces), &backend).unwrap())
        };
        let direct = draw(1.0, 1);
        let bounced = draw(1.0, 2);
        let unbounced = draw(0.0, 2);
        assert!(
            bounced > direct * 1.01,
            "{name}: the floor bounces light: {bounced} vs {direct}"
        );
        assert!(
            (unbounced - direct).abs() < 1e-5 * direct,
            "{name}: indirect 0: {unbounced} vs {direct}"
        );
    }
}

/// A lamp in fog before a black unlit wall: what reaches the camera is the light the fog
/// scatters, scaled by the lamp's volumetric scale (0: none).
#[test]
fn a_lights_volumetric_scale_scales_its_fog_light_in_the_tracers() {
    let black = Material {
        unlit: true,
        ..slab_material(Slab {
            base_color: [0.0, 0.0, 0.0, 1.0],
            ..Slab::default()
        })
    };
    let scene = |volumetric: f32| {
        let mut b = wall(&black);
        b.fog(&Fog {
            density: 0.1,
            albedo: [0.8; 3],
            ..Fog::default()
        })
        .unwrap();
        let scales = LightScales {
            volumetric,
            ..LightScales::default()
        };
        b.point_light(Vec3::new(0.5, 1.0, -WALL / 2.0), &lamp(2.0, scales));
        b.build().unwrap()
    };
    for (name, backend) in backends() {
        let draw = |s: f32| value(&render(&scene(s), &settings(8, 1), &backend).unwrap());
        let (full, double, none) = (draw(1.0), draw(2.0), draw(0.0));
        assert!(full > 1e-4, "{name}: the fog glows: {full}");
        assert!(
            (double - 2.0 * full).abs() < 1e-3 * full,
            "{name}: {double} vs {full}"
        );
        assert!(none.abs() < 1e-7, "{name}: no fog light: {none}");
    }
}

/// An unlit wall whose material drives its own fog (rgb, amount); `None`: no drive.
fn own_fog_wall(fog: Option<[f32; 4]>) -> Material {
    let drive = fog.map_or(String::new(), |[r, g, b, a]| {
        format!(
            r#"shader: (
                nodes: {{ "f": (op: "const.color", inputs: {{"value": Value(Vec4(({r:?}, {g:?}, {b:?}, {a:?})))}}) }},
                drives: {{ "pixel.fog": Link("f", "out") }},
            ),"#
        )
    });
    read_material(&format!(
        r#"(
            nodes: {{ "surface": Slab((base_color: (0.8, 0.2, 0.1, 1.0))) }},
            root: "surface",
            unlit: true,
            {drive}
        )"#
    ))
    .expect("an unlit material")
}

/// The CPU oracle follows a material's own fog as the renderer does: its colour over its amount
/// of the surface, in place of the scene's fog.
#[test]
fn a_materials_own_fog_replaces_the_scenes_in_the_cpu_tracer() {
    let scene = |fog: Option<[f32; 4]>, scene_fog: bool| {
        let mut b = wall(&own_fog_wall(fog));
        if scene_fog {
            b.fog(&Fog {
                density: 0.12,
                albedo: [0.0; 3],
                ..Fog::default()
            })
            .unwrap();
        }
        b.build().unwrap()
    };
    let draw = |fog, scene_fog| {
        render(&scene(fog, scene_fog), &settings(1, 1), &Backend::Cpu)
            .unwrap()
            .pixels[5]
    };
    let plain = draw(None, false);
    let hazed = draw(None, true);
    assert!(hazed[0] < 0.9 * plain[0], "the scene's fog shows");
    let want = [
        0.5 * 0.8 + 0.5 * 0.2,
        0.5 * 0.2 + 0.5 * 0.4,
        0.5 * 0.1 + 0.5 * 0.6,
    ];
    for scene_fog in [false, true] {
        let own = draw(Some([0.2, 0.4, 0.6, 0.5]), scene_fog);
        for (o, w) in own.iter().zip(want) {
            assert!(
                (o - w).abs() < 1e-4,
                "scene fog {scene_fog}: {own:?} vs {want:?}"
            );
        }
    }
}

/// Things nearer a lamp than its shadows' `near` cast none, on every backend: a lamp sealed in a
/// box lights the wall once the box is within it, and a board farther off still casts (M7).
#[test]
fn what_is_within_a_lamps_near_distance_casts_no_shadow() {
    // A lantern's arm 0.75 m from the lamp toward the lit spot, 0.53 m along each axis: within the
    // cube the shadow maps skip, though farther than `near` itself.
    let scene = |near: f32, board: bool, arm: bool| {
        let mut b = wall(&matte());
        let lamp = Vec3::new(0.0, 4.0, -WALL + 3.0);
        place(&mut b, &matte(), Vec3::splat(0.5), lamp);
        if arm {
            let at = lamp + Vec3::new(0.0, -1.0, -1.0) * 0.53;
            place(&mut b, &matte(), Vec3::splat(0.05), at);
        }
        if board {
            let halfway = (lamp + Vec3::new(0.0, 1.0, -WALL)) * 0.5;
            place(&mut b, &matte(), Vec3::new(1.0, 1.0, 0.1), halfway);
        }
        b.point_light(
            lamp,
            &PointLight {
                intensity_lumens: 4000.0,
                range: 20.0,
                shadows: Some(concordia_render_types::LocalShadowSettings {
                    near,
                    ..Default::default()
                }),
                ..PointLight::default()
            },
        );
        b.build().unwrap()
    };
    let (sealed, open) = (scene(0.05, false, false), scene(0.6, false, false));
    let (behind, armed) = (scene(0.6, true, false), scene(0.6, false, true));
    for (name, backend) in backends() {
        let draw = |s| value(&render(s, &settings(1, 1), &backend).unwrap());
        let (sealed, open) = (draw(&sealed), draw(&open));
        assert!(sealed < 1e-4 && open > 1e-2, "{name}: {sealed} {open}");
        let (behind, armed) = (draw(&behind), draw(&armed));
        assert!(behind < 1e-4, "{name}: the board casts: {behind}");
        assert!(
            (armed - open).abs() < 1e-3 * open,
            "{name}: the arm casts: {armed} of {open}"
        );
    }
}
