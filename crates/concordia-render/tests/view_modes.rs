//! Viewport view modes (M1 phase 1.16): debug views of what the renderer does. Each mode has a
//! golden (inspected by eye once), plus structural checks that do not depend on the goldens.

mod common;

use common::{M1, Scene, check_golden, differing, pixel, renderer};
use concordia_core::math::{Quat, Vec3};
use concordia_render::shadow::CascadeSettings;
use concordia_render::{Camera, DirectionalLight, Image, PointLight, Renderer, View, ViewMode};

const W: u32 = 320;
const H: u32 = 180;

/// A grey ground, a red cube, a smooth metal sphere, a shadowing sun and three point lights.
fn scene() -> Scene {
    scene_seen_by(Camera::reference())
}

/// [`scene`] seen by `camera`.
fn scene_seen_by(camera: Camera) -> Scene {
    let mut s = Scene::new();
    let grey = s.material(
        "grey",
        M1 {
            base_color: [0.5, 0.5, 0.5, 1.0],
            roughness: 0.8,
            metallic: 0.0,
            ..M1::default()
        },
    );
    let red = s.material(
        "red",
        M1 {
            base_color: [0.8, 0.1, 0.1, 1.0],
            roughness: 0.5,
            metallic: 0.0,
            ..M1::default()
        },
    );
    let metal = s.material(
        "metal",
        M1 {
            base_color: [0.9, 0.9, 0.9, 1.0],
            roughness: 0.2,
            metallic: 1.0,
            ..M1::default()
        },
    );
    s.mesh("plane", grey, Vec3::ZERO, Quat::IDENTITY, Vec3::splat(20.0));
    s.mesh(
        "cube",
        red,
        Vec3::new(-1.0, 0.5, 0.0),
        Quat::from_rotation_y(0.4),
        Vec3::ONE,
    );
    s.mesh(
        "sphere",
        metal,
        Vec3::new(1.2, 0.6, 0.5),
        Quat::IDENTITY,
        Vec3::splat(1.2),
    );
    let sun = s.sun(Vec3::new(-0.4, -1.0, -0.3), 20_000.0);
    s.world
        .insert(
            sun,
            DirectionalLight {
                color: [1.0; 3],
                illuminance_lux: 20_000.0,
                shadows: Some(CascadeSettings {
                    cascades: 3,
                    resolution: 1024,
                    ..CascadeSettings::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
    for (i, x) in [-3.0f32, 0.0, 3.0].into_iter().enumerate() {
        let light = s.entity(Vec3::new(x, 1.0, 2.0), Quat::IDENTITY, Vec3::ONE);
        let mut color = [0.2; 3];
        color[i] = 1.0;
        s.world
            .insert(
                light,
                PointLight {
                    color,
                    intensity_lumens: 100_000.0,
                    range: 6.0,
                    ..Default::default()
                },
            )
            .unwrap();
    }
    s.camera(EYE, TARGET, camera);
    s
}

const EYE: Vec3 = Vec3::new(0.0, 3.0, 8.0);
const TARGET: Vec3 = Vec3::new(0.0, 0.3, 0.0);

/// Where `point` lands in the image.
fn project(point: Vec3) -> [u32; 2] {
    let view = View {
        eye: EYE,
        target: TARGET,
        projection: Camera::reference().projection,
    };
    let [x, y] = view.project(point, W as f32, H as f32).expect("in view");
    [x as u32, y as u32]
}

fn render(r: &mut Renderer, s: &mut Scene, mode: ViewMode) -> Image {
    s.render_mode(r, W, H, mode)
}

const MODES: [(ViewMode, &str); 9] = [
    (ViewMode::lit, "lit"),
    (ViewMode::unlit, "unlit"),
    (ViewMode::wireframe, "wireframe"),
    (ViewMode::normals, "normals"),
    (ViewMode::albedo, "albedo"),
    (ViewMode::roughness_metallic, "roughness_metallic"),
    (ViewMode::overdraw, "overdraw"),
    (ViewMode::shadow_cascades, "shadow_cascades"),
    (ViewMode::light_clusters, "light_clusters"),
];

/// The post stack's views (M16 16.7a): each shows one effect's own output over the lit scene.
const POST_MODES: [(ViewMode, &str); 3] = [
    (ViewMode::bloom, "bloom"),
    (ViewMode::exposure_histogram, "exposure_histogram"),
    (ViewMode::coc, "coc"),
];

/// The scene with the camera a post view's golden wants: auto-exposure for the histogram, a
/// focus between the cube and the sphere for the circle of confusion.
fn post_scene(mode: ViewMode) -> Scene {
    let camera = Camera {
        exposure: match mode {
            ViewMode::exposure_histogram => concordia_render::Exposure {
                // The meter uncalibrated, as when the golden was blessed (M16 16.8).
                mode: concordia_render::ExposureMode::Auto(concordia_render::AutoExposure {
                    calibration_ev: 0.0,
                    ..Default::default()
                }),
                compensation: 0.0,
            },
            _ => Camera::reference().exposure,
        },
        depth_of_field: concordia_render::DepthOfField {
            enabled: mode == ViewMode::coc,
            aperture: 2.0,
            focus_distance: 8.0,
            ..Default::default()
        },
        ..Camera::reference()
    };
    scene_seen_by(camera)
}

#[test]
fn every_view_mode_matches_its_golden() {
    let Some(mut r) = renderer() else { return };
    let mut s = scene();
    let failed: Vec<String> = MODES
        .into_iter()
        .filter_map(|(mode, name)| {
            let image = render(&mut r, &mut s, mode);
            check_golden(&format!("view_mode_{name}"), &image).err()
        })
        .collect();
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn every_view_mode_differs_from_lit() {
    let Some(mut r) = renderer() else { return };
    let mut s = scene();
    let lit = render(&mut r, &mut s, ViewMode::lit);
    for (mode, name) in MODES[1..].iter().chain(&POST_MODES) {
        let image = render(&mut r, &mut s, *mode);
        let changed = lit
            .rgba
            .chunks(4)
            .zip(image.rgba.chunks(4))
            .filter(|(a, b)| a != b)
            .count();
        assert!(
            changed > (W * H / 10) as usize,
            "{name} changed only {changed} pixels"
        );
    }
}

/// The post views' goldens (M16 16.7a; the lead blesses them), in the same scene as the others.
#[test]
fn view_modes_render_goldens() {
    let failed: Vec<String> = POST_MODES
        .into_iter()
        .filter_map(|(mode, name)| {
            // A fresh renderer each, so auto-exposure primes the same way every run.
            let mut r = renderer()?;
            let image = render(&mut r, &mut post_scene(mode), mode);
            check_golden(&format!("view_mode_{name}"), &image).err()
        })
        .collect();
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// The ground, below the objects in the image's bottom middle.
const GROUND: (u32, u32) = (W / 2, H - 8);

fn near(got: u8, want: u8, name: &str) {
    assert!(got.abs_diff(want) <= 3, "{name}: {got} vs {want}");
}

#[test]
fn data_views_show_raw_material_and_geometry_values() {
    let Some(mut r) = renderer() else { return };
    let mut s = scene();
    let (x, y) = GROUND;
    // sRGB encodings: 0.5 → 188, 0.8 → 231, 1.0 → 255, 0 → 0.
    let normals = pixel(&render(&mut r, &mut s, ViewMode::normals), x, y);
    near(normals[0], 188, "normal x (0)");
    near(normals[1], 255, "normal y (1)");
    near(normals[2], 188, "normal z (0)");
    let albedo = pixel(&render(&mut r, &mut s, ViewMode::albedo), x, y);
    for c in &albedo[..3] {
        near(*c, 188, "grey albedo");
    }
    let rm = pixel(&render(&mut r, &mut s, ViewMode::roughness_metallic), x, y);
    near(rm[0], 0, "unused red");
    near(rm[1], 231, "roughness 0.8 in green");
    near(rm[2], 0, "metallic 0 in blue");
}

#[test]
fn overdraw_is_brighter_where_surfaces_overlap() {
    let Some(mut r) = renderer() else { return };
    let mut s = scene();
    let image = render(&mut r, &mut s, ViewMode::overdraw);
    let luma = |p: [u8; 4]| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]);
    let ground_only = luma(pixel(&image, GROUND.0, GROUND.1));
    // The cube's center on screen: it covers the ground behind it.
    let cube = project(Vec3::new(-1.0, 0.5, 0.0));
    let over = luma(pixel(&image, cube[0], cube[1]));
    assert!(
        over > ground_only,
        "cube over ground {over} vs ground {ground_only}"
    );
}

/// A ground, a red cube and a glowing cube under the test sky (image-based light), with a sun and
/// a point light and the sky drawn behind (`lights`), or without them, the glow or the sky.
fn sky_lit(lights: bool) -> Scene {
    let mut s = Scene::new();
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/hdri/kloofendal_48d_partly_cloudy_puresky_512.hdr"
    ))
    .unwrap();
    let texture = concordia_assets::decode_image(&bytes, &Default::default()).unwrap();
    let map = s.assets.insert_texture("sky", texture);
    let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    let environment = concordia_render::Environment {
        map,
        // A daylight sky under the default exposure (EV 15).
        intensity: 10_000.0,
        skybox: lights,
        material: None,
        background: None,
        ambient: Default::default(),
    };
    s.world.insert(id, environment).unwrap();
    let lit = |base: [f32; 3], emissive: [f32; 3]| M1 {
        base_color: [base[0], base[1], base[2], 1.0],
        roughness: 0.6,
        metallic: 0.0,
        emissive,
        ..M1::default()
    };
    let grey = s.material("grey", lit([0.5; 3], [0.0; 3]));
    let red = s.material("red", lit([0.8, 0.1, 0.1], [0.0; 3]));
    let glow = s.material("glow", lit([0.3; 3], [if lights { 40.0 } else { 0.0 }; 3]));
    s.mesh("plane", grey, Vec3::ZERO, Quat::IDENTITY, Vec3::splat(20.0));
    let at = |x: f32| Vec3::new(x, 0.5, 0.0);
    s.mesh("cube", red, at(-1.0), Quat::from_rotation_y(0.4), Vec3::ONE);
    s.mesh("cube", glow, at(1.2), Quat::IDENTITY, Vec3::ONE);
    if lights {
        s.sun(Vec3::new(-0.4, -1.0, -0.3), 20_000.0);
        let light = s.entity(Vec3::new(0.0, 1.0, 2.0), Quat::IDENTITY, Vec3::ONE);
        let point = PointLight {
            intensity_lumens: 100_000.0,
            range: 6.0,
            ..Default::default()
        };
        s.world.insert(light, point).unwrap();
    }
    let camera = Camera {
        clear: [0.0, 0.0, 0.0, 1.0],
        ..Camera::reference()
    };
    s.camera(EYE, TARGET, camera);
    s
}

/// The `gi_only` view (M9 9.9b; black background and unlit surfaces, 9.6c) is what GI and the environment add, without the lights, emission
/// or the background (the path tracer's indirect-only references): with GI off, the lit image of
/// the scene with its lights, glow and sky taken away.
#[test]
fn gi_only_view_leaves_out_the_lights_emission_and_background() {
    let Some(mut r) = renderer() else { return };
    let indirect = render(&mut r, &mut sky_lit(true), ViewMode::gi_only);
    let lit = render(&mut r, &mut sky_lit(true), ViewMode::lit);
    let ambient = render(&mut r, &mut sky_lit(false), ViewMode::lit);
    let off = differing(&indirect, &ambient, 2);
    assert!(off <= (W * H / 1000) as usize, "{off} pixels differ");
    assert!(
        differing(&indirect, &lit, 8) > (W * H / 4) as usize,
        "the lights and the sky are gone"
    );
    let ground = pixel(&indirect, GROUND.0, GROUND.1);
    assert!(
        ground[..3].iter().all(|&c| c > 10),
        "the sky lights the ground: {ground:?}"
    );
}

/// View modes are appended, never reordered: a mode's position is its shader index and what
/// saved requests name (M11 11.8.3 appended `vfx_overdraw`, M10 10.8 `shadow_transmittance`,
/// M5 5.0 `uv` and `texel_density`, M16 16.7a `bloom`, `exposure_histogram` and `coc`, M15
/// 15.4a `uv1`).
#[test]
fn view_mode_order_is_stable() {
    let names = [
        "lit",
        "unlit",
        "wireframe",
        "normals",
        "albedo",
        "roughness_metallic",
        "overdraw",
        "shadow_cascades",
        "light_clusters",
        "closures",
        "haze",
        "fuzz",
        "subsurface",
        "thin_film",
        "lod",
        "meshlets",
        "triangles",
        "motion",
        "occlusion",
        "hzb",
        "vsm_pages",
        "vsm_levels",
        "vsm_cache",
        "shadow_mask",
        "prepass_normals",
        "surface_cache",
        "cards",
        "distance_fields",
        "screen_gather",
        "gi_only",
        "radiance_cache",
        "vfx_overdraw",
        "shadow_transmittance",
        "uv",
        "texel_density",
        "bloom",
        "exposure_histogram",
        "coc",
        "uv1",
    ];
    use concordia_reflect::Reflect;
    let schema = concordia_reflect::schema_for(ViewMode::type_info());
    let listed: Vec<String> = schema["oneOf"]
        .as_array()
        .expect("an enum")
        .iter()
        .map(|v| v["const"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(listed, names);
}
