//! Per-material fog and shadow receiving in the path tracers (M21 21.48, ADR-0483): the CPU
//! oracle and the GPU tracer agree with the renderer's rules. On every backend.
//! - A wall whose material has fog off traces as with no fog at all: the fog medium (every
//!   backend) and the height fog (CPU) leave it alone; the default material is fogged.
//! - A sunlit wall behind a blocker is black where the blocker shadows it; with
//!   `receive_shadows` off it is exactly as lit as with no blocker (one bounce: direct light only).

mod common;

use common::backends;
use concordia_assets::{Material, MaterialNode, Slab};
use concordia_core::math::{Mat4, Quat, Vec3};
use concordia_pathtrace::{HdrImage, SceneBuilder, Settings, render};
use concordia_render_types::{Camera, DirectionalLight, Fog, HeightFog, Projection, Tonemap};

const EYE: Vec3 = Vec3::new(0.0, 1.0, 0.0);
const WALL: f32 = 8.0;

fn material(value: f32, unlit: bool, fog: bool, receive_shadows: bool) -> Material {
    let slab = Slab {
        base_color: [value, value, value, 1.0],
        roughness: 1.0,
        ..Slab::default()
    };
    Material {
        nodes: [("s".to_owned(), MaterialNode::Slab(slab))].into(),
        root: "s".to_owned(),
        unlit,
        fog,
        receive_shadows,
        ..Material::default()
    }
}

fn cube(b: &mut SceneBuilder) -> concordia_pathtrace::MeshId {
    match concordia_assets::Builtin::of(&"builtin:mesh/cube".parse().unwrap()) {
        Some(concordia_assets::BuiltinAsset::Mesh(m)) => b.mesh(&m).unwrap(),
        _ => panic!("the built-in cube"),
    }
}

/// An orthographic camera at `EYE` looking along −Z at a wall of `wall` whose face is `WALL`
/// metres away.
fn wall(wall: &Material) -> SceneBuilder {
    let mut b = SceneBuilder::new();
    let cube = cube(&mut b);
    let face = b.material(wall).unwrap();
    b.instance(
        cube,
        Mat4::from_scale_rotation_translation(
            Vec3::new(40.0, 40.0, 1.0),
            Quat::IDENTITY,
            Vec3::new(0.0, 0.0, -WALL - 0.5),
        ),
        face,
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

fn settings(spp: u32, max_bounces: u32) -> Settings {
    Settings {
        width: 4,
        height: 4,
        spp,
        seed: 5,
        max_bounces,
        threads: None,
        firefly_cap: None,
        light: concordia_pathtrace::LightPaths::All,
    }
}

fn close(a: &HdrImage, b: &HdrImage, what: &str) {
    for (p, q) in a.pixels.iter().zip(&b.pixels) {
        for (x, y) in p.iter().zip(q) {
            assert!(
                (x - y).abs() <= 1e-4 * y.abs().max(1e-3),
                "{what}: {p:?} vs {q:?}"
            );
        }
    }
}

#[test]
fn a_wall_with_fog_off_traces_as_without_fog() {
    let fog = Fog {
        density: 0.12,
        albedo: [0.0; 3],
        ..Fog::default()
    };
    let fogless = material(0.5, true, false, true);
    let plain = wall(&fogless).build().unwrap();
    let mut b = wall(&fogless);
    b.fog(&fog).unwrap();
    let off = b.build().unwrap();
    let mut b = wall(&material(0.5, true, true, true));
    b.fog(&fog).unwrap();
    let on = b.build().unwrap();
    for (name, backend) in backends() {
        let clear = render(&plain, &settings(2, 4), &backend).unwrap();
        let skipped = render(&off, &settings(2, 4), &backend).unwrap();
        let fogged = render(&on, &settings(2, 4), &backend).unwrap();
        close(&skipped, &clear, name);
        assert!(
            fogged.pixels[0][0] < 0.9 * clear.pixels[0][0],
            "{name}: the default material is fogged"
        );
    }
    let height = HeightFog {
        density: 0.1,
        inscattering_color: [1.0, 0.5, 0.0],
        intensity: 0.4,
        ..HeightFog::default()
    };
    let mut b = wall(&fogless);
    b.height_fog(&height).unwrap();
    let off = b.build().unwrap();
    let clear = render(&plain, &settings(1, 4), &concordia_pathtrace::Backend::Cpu).unwrap();
    let skipped = render(&off, &settings(1, 4), &concordia_pathtrace::Backend::Cpu).unwrap();
    close(&skipped, &clear, "height fog");
}

#[test]
fn a_wall_that_receives_no_shadows_is_lit_through_a_blocker() {
    // The sun travels along (−1, 0, −1)/√2, so the wall point the camera sees, (0, 1, −8), looks
    // toward the sun through (4, 1, −4), where a 2 m cube stands, out of the camera's view.
    let travel = Vec3::new(-1.0, 0.0, -1.0).normalize();
    let scene = |receive: bool, blocked: bool| {
        let mut b = wall(&material(0.5, false, true, receive));
        if blocked {
            let cube = cube(&mut b);
            let grey = b.material(&material(0.5, false, true, true)).unwrap();
            b.instance(
                cube,
                Mat4::from_scale_rotation_translation(
                    Vec3::splat(2.0),
                    Quat::IDENTITY,
                    Vec3::new(4.0, 1.0, -4.0),
                ),
                grey,
            );
        }
        b.sun(
            travel,
            &DirectionalLight {
                illuminance_lux: 2.0,
                ..DirectionalLight::default()
            },
        );
        b.build().unwrap()
    };
    for (name, backend) in backends() {
        let draw =
            |receive, blocked| render(&scene(receive, blocked), &settings(2, 1), &backend).unwrap();
        let open = draw(true, false);
        let shadowed = draw(true, true);
        let through = draw(false, true);
        assert!(open.pixels[0][0] > 0.1, "{name}: the sun lights the wall");
        assert!(
            shadowed.pixels[0][0] < 1e-4,
            "{name}: the blocker shadows it"
        );
        close(&through, &open, name);
    }
}
