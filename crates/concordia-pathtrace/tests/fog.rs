//! Fog in the path tracer (M9 9.8a2): the medium (`concordia_render_types::Fog`) sits between the
//! camera and what it sees. Camera rays are attenuated by Beer–Lambert transmittance and gain light
//! scattered once toward the camera from the sun and the punctual lights (shadowed by geometry; the
//! lights reach the medium unattenuated, as in the renderer). On every backend.

mod common;

use common::{backends, mean_value};
use concordia_assets::{Material, MaterialNode, Slab};
use concordia_core::math::{Mat4, Quat, Vec3};
use concordia_pathtrace::{HdrImage, Scene, SceneBuilder, Settings, render};
use concordia_render_types::{Camera, DirectionalLight, Fog, PointLight, Projection, Tonemap};

/// The camera's height and the wall's distance in front of it.
const EYE: Vec3 = Vec3::new(0.0, 1.0, 0.0);
const WALL: f32 = 8.0;

fn unlit(value: f32) -> Material {
    let slab = Slab {
        base_color: [value, value, value, 1.0],
        ..Slab::default()
    };
    Material {
        nodes: [("s".to_owned(), MaterialNode::Slab(slab))].into(),
        root: "s".to_owned(),
        unlit: true,
        ..Material::default()
    }
}

fn cube(b: &mut SceneBuilder) -> concordia_pathtrace::MeshId {
    match concordia_assets::Builtin::of(&"builtin:mesh/cube".parse().unwrap()) {
        Some(concordia_assets::BuiltinAsset::Mesh(m)) => b.mesh(&m).unwrap(),
        _ => panic!("the built-in cube"),
    }
}

/// An orthographic camera at `EYE` looking along −Z (`height` metres of view) at an unlit wall of
/// `value` whose face is `WALL` metres away, optionally in `fog`.
fn wall(value: f32, height: f32, fog: Option<&Fog>) -> SceneBuilder {
    let mut b = SceneBuilder::new();
    let cube = cube(&mut b);
    let face = b.material(&unlit(value)).unwrap();
    b.instance(
        cube,
        Mat4::from_scale_rotation_translation(
            Vec3::new(40.0, 40.0, 1.0),
            Quat::IDENTITY,
            Vec3::new(0.0, 0.0, -WALL - 0.5),
        ),
        face,
    );
    if let Some(fog) = fog {
        b.fog(fog).unwrap();
    }
    b.camera(
        Mat4::from_translation(EYE),
        &Camera {
            projection: Projection::Orthographic {
                height,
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

fn settings(size: u32, spp: u32) -> Settings {
    Settings {
        width: size,
        height: size,
        spp,
        seed: 3,
        max_bounces: 4,
        threads: None,
        firefly_cap: None,
        light: concordia_pathtrace::LightPaths::All,
    }
}

/// The height of row `y`'s centre in a `size`-row view `height` metres tall about `EYE`.
fn row_height(y: u32, size: u32, height: f32) -> f32 {
    EYE.y + (0.5 - (y as f32 + 0.5) / size as f32) * height
}

fn pixel(image: &HdrImage, x: u32, y: u32) -> Vec3 {
    Vec3::from_array(image.pixels[(y * image.width + x) as usize])
}

/// Absorbing fog (albedo 0) leaves the wall at exp(−τ) of its brightness, τ the optical depth along
/// each pixel's ray: homogeneous and falling with height.
#[test]
fn traced_fog_attenuates_by_beer_lambert() {
    let (size, height) = (8, 0.02);
    for fog in [
        Fog {
            density: 0.12,
            albedo: [0.0; 3],
            ..Fog::default()
        },
        Fog {
            density: 0.3,
            albedo: [0.0; 3],
            height_falloff: 0.8,
            base_height: 0.5,
            ..Fog::default()
        },
    ] {
        let scene = wall(0.5, height, Some(&fog)).build().unwrap();
        for (name, backend) in backends() {
            let image = render(&scene, &settings(size, 4), &backend).unwrap();
            for y in 0..size {
                let from = Vec3::new(0.0, row_height(y, size, height), 0.0);
                let want = 0.5 * fog.transmittance(from, Vec3::NEG_Z, WALL);
                for x in 0..size {
                    let got = pixel(&image, x, y).x;
                    assert!(
                        (got - want).abs() <= 0.005 * want,
                        "{name}: {fog:?} row {y}: {got} vs exp(-τ) × 0.5 = {want}"
                    );
                }
            }
        }
    }
}

/// A sun (unshadowed) through fog in front of a black wall: every sample's in-scattered light is
/// exactly albedo × E × phase × (1 − T(wall)), so the image is that, noise-free.
#[test]
fn traced_single_scatter_from_the_sun_is_the_closed_form() {
    let travel = Vec3::new(0.0, -1.0, -1.0).normalize();
    let lux = 2.0;
    for fog in [
        Fog {
            density: 0.15,
            albedo: [0.8, 0.6, 0.4],
            anisotropy: 0.4,
            ..Fog::default()
        },
        Fog {
            density: 0.2,
            albedo: [0.9; 3],
            anisotropy: -0.3,
            height_falloff: 0.5,
            base_height: 0.0,
            ambient_scale: 1.0,
        },
    ] {
        let mut b = wall(0.0, 0.2, Some(&fog));
        b.sun(
            travel,
            &DirectionalLight {
                illuminance_lux: lux,
                ..DirectionalLight::default()
            },
        );
        let scene = b.build().unwrap();
        // Exposure 1: exposed radiance is radiance.
        let cos = (-travel).dot(Vec3::NEG_Z);
        let scatter = 1.0 - fog.transmittance(EYE, Vec3::NEG_Z, WALL);
        let want = Vec3::from_array(fog.albedo) * lux * fog.phase(cos) * scatter;
        for (name, backend) in backends() {
            let got = mean(&render(&scene, &settings(4, 8), &backend).unwrap());
            assert!(
                (got - want).abs().max_element() <= 0.01 * want.max_element(),
                "{name}: {fog:?}: {got} vs {want}"
            );
        }
    }
}

/// An indirect render (`LightPaths::Indirect`, M9 9.6c) leaves out the sun's single scattering
/// on the camera's segment as it leaves out a first surface's direct light: a black wall in sunlit
/// fog, which shows the fog's light in a full render, traces black.
#[test]
fn an_indirect_render_leaves_out_the_fogs_single_scattering() {
    let fog = Fog {
        density: 0.15,
        albedo: [0.8, 0.6, 0.4],
        ..Fog::default()
    };
    let mut b = wall(0.0, 0.2, Some(&fog));
    b.sun(
        Vec3::new(0.0, -1.0, -1.0).normalize(),
        &DirectionalLight {
            illuminance_lux: 2.0,
            ..DirectionalLight::default()
        },
    );
    let scene = b.build().unwrap();
    for (name, backend) in backends() {
        let all = mean(&render(&scene, &settings(4, 8), &backend).unwrap());
        assert!(all.max_element() > 0.01, "{name}: the fog scatters: {all}");
        let indirect = Settings {
            light: concordia_pathtrace::LightPaths::Indirect,
            ..settings(4, 8)
        };
        let got = mean(&render(&scene, &indirect, &backend).unwrap());
        assert_eq!(got, Vec3::ZERO, "{name}: indirect: {got}");
    }
}

/// A plate shadows the sun from the near half of the camera rays: only the far half scatters,
/// albedo × E × phase × (T(near half) − T(wall)).
#[test]
fn traced_single_scatter_is_shadowed_by_geometry() {
    let travel = Vec3::new(0.0, -1.0, -1.0).normalize();
    let fog = Fog {
        density: 0.15,
        albedo: [0.9; 3],
        anisotropy: 0.0,
        ..Fog::default()
    };
    let mut b = wall(0.0, 0.2, Some(&fog));
    // Light rises one metre for each metre toward +Z: from z, it crosses y = 4 at z + 3, so a
    // plate at y = 4 over z in [3 − WALL / 2, 3] shadows the points at z in [−WALL / 2, 0].
    let cube = cube(&mut b);
    let black = b.material(&unlit(0.0)).unwrap();
    b.instance(
        cube,
        Mat4::from_scale_rotation_translation(
            Vec3::new(40.0, 0.05, WALL / 2.0),
            Quat::IDENTITY,
            Vec3::new(0.0, 4.0, 3.0 - WALL / 4.0),
        ),
        black,
    );
    b.sun(
        travel,
        &DirectionalLight {
            illuminance_lux: 2.0,
            ..DirectionalLight::default()
        },
    );
    let scene = b.build().unwrap();
    let lit =
        fog.transmittance(EYE, Vec3::NEG_Z, WALL / 2.0) - fog.transmittance(EYE, Vec3::NEG_Z, WALL);
    let want = 0.9 * 2.0 * fog.phase((-travel).dot(Vec3::NEG_Z)) * lit;
    for (name, backend) in backends() {
        let got = mean(&render(&scene, &settings(8, 512), &backend).unwrap()).x;
        assert!(
            (got - want).abs() <= 0.02 * want,
            "{name}: {got} vs the far half's {want}"
        );
    }
}

/// A point light beside the camera ray: the traced pixel against the single-scattering integral
/// ∫ σs(t) T(t) p(θ) I window(d²) dt by the midpoint rule.
#[test]
fn traced_single_scatter_from_a_point_light_matches_the_integral() {
    let fog = Fog {
        density: 0.25,
        albedo: [0.7; 3],
        anisotropy: 0.3,
        height_falloff: 0.2,
        base_height: 0.0,
        ambient_scale: 1.0,
    };
    let light = PointLight {
        intensity_lumens: 400.0,
        range: 20.0,
        ..PointLight::default()
    };
    let at = Vec3::new(0.6, EYE.y, -3.0);
    let mut b = wall(0.0, 0.02, Some(&fog));
    b.point_light(at, &light);
    let scene = b.build().unwrap();
    let candela = concordia_render_types::candela(light.intensity_lumens);
    let steps = 20_000;
    let dt = WALL / steps as f32;
    let want: f64 = (0..steps)
        .map(|i| {
            let t = (i as f32 + 0.5) * dt;
            let p = EYE + Vec3::NEG_Z * t;
            let to = at - p;
            let window = concordia_render_types::distance_window(to.length_squared(), light.range);
            let cos = (-to.normalize()).dot(Vec3::Z);
            let term = 0.7
                * fog.extinction_at(p.y)
                * fog.transmittance(EYE, Vec3::NEG_Z, t)
                * fog.phase(cos)
                * candela
                * window
                * dt;
            f64::from(term)
        })
        .sum();
    for (name, backend) in backends() {
        let got = f64::from(mean(&render(&scene, &settings(4, 4096), &backend).unwrap()).x);
        assert!(
            (got - want).abs() <= 0.03 * want,
            "{name}: {got} vs the integral's {want}"
        );
    }
}

/// Fog is lit by the surfaces it sees (M9 9.8b1), not only by the lights: inside a closed box
/// whose black, non-reflecting walls glow at `L`, every point of the fog sees `L` in every direction, so a ray to
/// a wall `d` away shows L × T(d) + albedo × L × (1 − T(d)), noise-free (within 0.5%). An
/// indirect render keeps the scattered part (that light reached the fog off a surface) and leaves
/// out the wall's own glow, as it leaves out a first surface's emission.
#[test]
fn traced_fog_is_lit_by_the_surfaces_it_sees() {
    fog_lit_by_glowing_walls(1.0, 16);
}

/// The fog's ambient scale (M21 21.111) scales the light its points gather from the scene, as the
/// raster's froxel fog scales the lighting volume's; 0 (Godot's default) gathers none.
#[test]
fn the_fogs_ambient_scale_scales_the_light_it_gathers() {
    for ambient in [0.25, 0.0] {
        fog_lit_by_glowing_walls(ambient, 64);
    }
}

/// Fog inside a box of glowing walls: the walls seen through it plus `ambient` × albedo × glow ×
/// (1 − T) gathered, on every backend, at `spp` samples per pixel.
fn fog_lit_by_glowing_walls(ambient: f32, spp: u32) {
    let glow = 0.6;
    let half = 5.0;
    let fog = Fog {
        density: 0.15,
        albedo: [0.8, 0.6, 0.4],
        anisotropy: 0.4,
        ambient_scale: ambient,
        ..Fog::default()
    };
    let mut b = SceneBuilder::new();
    let cube = cube(&mut b);
    let slab = Slab {
        base_color: [0.0, 0.0, 0.0, 1.0],
        emissive: [glow; 3],
        // No specular lobe either: the walls only glow.
        metallic: 0.0,
        specular: 0.0,
        ..Slab::default()
    };
    let walls = b
        .material(&Material {
            nodes: [("s".to_owned(), MaterialNode::Slab(slab))].into(),
            root: "s".to_owned(),
            ..Material::default()
        })
        .unwrap();
    b.instance(
        cube,
        Mat4::from_scale_rotation_translation(Vec3::splat(2.0 * half), Quat::IDENTITY, EYE),
        walls,
    );
    b.fog(&fog).unwrap();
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
    let scene = b.build().unwrap();
    let t = fog.transmittance(EYE, Vec3::NEG_Z, half);
    let scattered = Vec3::from_array(fog.albedo) * glow * (1.0 - t) * ambient;
    for (name, backend) in backends() {
        for (light, want) in [
            (
                concordia_pathtrace::LightPaths::All,
                Vec3::splat(glow * t) + scattered,
            ),
            (concordia_pathtrace::LightPaths::Indirect, scattered),
        ] {
            let s = Settings {
                light,
                ..settings(4, spp)
            };
            let got = mean(&render(&scene, &s, &backend).unwrap());
            // The floor: the walls' grazing Fresnel reflects other walls (about 1e-5 of the glow).
            assert!(
                (got - want).abs().max_element() <= (0.005 * want.max_element()).max(1e-4 * glow),
                "{name} {light:?} ambient {ambient}: {got} vs L × T + ambient × albedo × L × (1 − T) = {want}"
            );
        }
    }
}

/// Fog is optional: a scene without it traces exactly as before, and a bad fog is refused.
#[test]
fn fog_is_validated_and_absent_fog_changes_nothing() {
    let bad = Fog {
        density: -1.0,
        ..Fog::default()
    };
    let err = wall(0.5, 1.0, None).fog(&bad).unwrap_err();
    assert!(err.to_string().contains("density"), "{err}");
    let plain = wall(0.5, 1.0, None).build().unwrap();
    assert_eq!(plain.fog, None);
    let clear = Fog {
        density: 0.0,
        ..Fog::default()
    };
    let thin = wall(0.5, 1.0, Some(&clear)).build().unwrap();
    for (name, backend) in backends() {
        let a = render(&plain, &settings(4, 2), &backend).unwrap();
        let b = render(&thin, &settings(4, 2), &backend).unwrap();
        assert!(mean_value(&a) > 0.4, "{name}: the wall shows");
        assert_eq!(a.pixels, b.pixels, "{name}: zero density is no fog");
    }
}

/// The GPU traces fogged, lit scenes as the CPU does (within their noise; one bounce of indirect
/// light keeps the noise low).
#[test]
fn gpu_and_cpu_trace_fog_alike() {
    let Some((_, gpu)) = backends().into_iter().find(|(n, _)| *n == "gpu") else {
        return;
    };
    let scene = fogged_boxes();
    let draw = |seed, backend: &concordia_pathtrace::Backend| {
        render(
            &scene,
            &Settings {
                seed,
                max_bounces: 2,
                ..settings(16, 512)
            },
            backend,
        )
        .unwrap()
    };
    let (cpu_a, cpu_b, gpu_a) = (
        draw(1, &concordia_pathtrace::Backend::Cpu),
        draw(2, &concordia_pathtrace::Backend::Cpu),
        draw(3, &gpu),
    );
    let noise = common::rmse(&cpu_a, &cpu_b);
    let apart = common::rmse(&gpu_a, &cpu_a);
    assert!(
        apart <= 1.5 * noise,
        "gpu vs cpu rmse {apart} against the noise {noise}"
    );
    // The means differ no more than three times two CPU seeds' do (plus 0.5%).
    let (g, c, b) = (mean(&gpu_a), mean(&cpu_a), mean(&cpu_b));
    let slack = 3.0 * (b - c).abs().max_element() + 0.005 * c.max_element();
    assert!(
        (g - c).abs().max_element() <= slack,
        "means {g} vs {c} (another seed {b})"
    );
}

/// `common::lit_boxes` with height fog.
fn fogged_boxes() -> Scene {
    let mut scene = common::lit_boxes();
    scene.fog = Some(Fog {
        density: 0.3,
        albedo: [0.8; 3],
        anisotropy: 0.3,
        height_falloff: 0.6,
        base_height: 0.0,
        ambient_scale: 1.0,
    });
    scene
}

fn mean(image: &HdrImage) -> Vec3 {
    image
        .pixels
        .iter()
        .map(|p| Vec3::from_array(*p))
        .sum::<Vec3>()
        / image.pixels.len() as f32
}

/// Height fog (M21 21.44) over the wall: each pixel is the wall seen through the fog's opacity,
/// blended toward its inscattering colour, as `HeightFog::sample` evaluates it (every backend;
/// scenes with height fog trace on the CPU).
#[test]
fn traced_height_fog_matches_its_evaluation() {
    use concordia_render_types::{FogFalloff, HeightFog};
    let (size, height) = (8, 2.0);
    for fog in [
        HeightFog {
            density: 0.1,
            height_falloff: 0.6,
            base_height: 0.5,
            inscattering_color: [1.0, 0.5, 0.0],
            intensity: 0.4,
            ..HeightFog::default()
        },
        HeightFog {
            falloff: FogFalloff::Depth {
                begin: 2.0,
                end: 12.0,
                curve: 1.0,
            },
            max_opacity: 0.7,
            inscattering_color: [0.0, 0.0, 1.0],
            intensity: 0.3,
            ..HeightFog::default()
        },
    ] {
        let mut b = wall(0.5, height, None);
        b.height_fog(&fog).unwrap();
        let scene = b.build().unwrap();
        for (name, backend) in backends() {
            let image = render(&scene, &settings(size, 1), &backend).unwrap();
            for y in 0..size {
                let from = Vec3::new(0.0, row_height(y, size, height), 0.0);
                let want = fog
                    .sample(from, Vec3::NEG_Z, WALL, (0.0, None, Vec3::ZERO))
                    .apply(Vec3::splat(0.5));
                let got = pixel(&image, size / 2, y);
                assert!(
                    (got - want).abs().max_element() < 0.02,
                    "{name} {fog:?} row {y}: {got} vs {want}"
                );
            }
        }
    }
}

/// A solid background (M21 21.44) is what camera rays that miss see, and height fog reaches it by
/// its sky affect.
#[test]
fn traced_background_shows_behind_the_scene_through_the_fog() {
    use concordia_render_types::HeightFog;
    let sky = |fog: Option<&HeightFog>| {
        let mut b = SceneBuilder::new();
        b.camera(
            Mat4::from_translation(EYE),
            &Camera {
                exposure_ev100: (1.0f32 / 1.2).log2(),
                tonemap: Tonemap::Linear,
                ..Camera::default()
            },
        );
        // The background replaces the visible sky (without one, misses show the clear colour).
        b.environment(concordia_pathtrace::EnvMap::uniform([1.0; 3], 1.0));
        b.background(Vec3::new(0.0, 0.25, 0.5));
        if let Some(fog) = fog {
            b.height_fog(fog).unwrap();
        }
        b.build().unwrap()
    };
    let fog = HeightFog {
        density: 1.0,
        height_falloff: 0.0,
        inscattering_color: [1.0, 0.0, 0.0],
        intensity: 0.5,
        sky_affect: 0.5,
        ..HeightFog::default()
    };
    let (clear, fogged) = (sky(None), sky(Some(&fog)));
    for (name, backend) in backends() {
        let seen = pixel(&render(&clear, &settings(4, 1), &backend).unwrap(), 2, 2);
        assert!(
            (seen - Vec3::new(0.0, 0.25, 0.5)).abs().max_element() < 1e-3,
            "{name}: {seen}"
        );
        let seen = pixel(&render(&fogged, &settings(4, 1), &backend).unwrap(), 2, 2);
        let want = Vec3::new(0.25, 0.125, 0.25);
        assert!(
            (seen - want).abs().max_element() < 1e-3,
            "{name}: half the fog over the background: {seen} vs {want}"
        );
    }
}
