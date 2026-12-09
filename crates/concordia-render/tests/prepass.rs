//! The camera prepass's normals and roughness target (M9 9.0b4): what it holds against the
//! forward pass's debug views, on both meshlet routes.

mod common;

use common::{M1, Scene, meshlet_renderers, renderer};
use concordia_core::math::{Quat, Vec3};
use concordia_render::{Camera, Msaa, Renderer, ViewMode};

const W: u32 = 192;
const H: u32 = 128;

/// A ground, a cube and a sphere of three roughnesses, seen from above at an angle.
fn scene() -> Scene {
    let mut s = Scene::new();
    let material = |s: &mut Scene, name: &str, roughness: f32, metallic: f32| {
        s.material(
            name,
            M1 {
                base_color: [0.6, 0.5, 0.4, 1.0],
                roughness,
                metallic,
                ..M1::default()
            },
        )
    };
    let ground = material(&mut s, "ground", 0.9, 0.0);
    let cube = material(&mut s, "cube", 0.45, 0.0);
    let ball = material(&mut s, "ball", 0.2, 1.0);
    s.mesh(
        "plane",
        ground,
        Vec3::ZERO,
        Quat::IDENTITY,
        Vec3::splat(12.0),
    );
    s.mesh(
        "cube",
        cube,
        Vec3::new(-1.0, 0.5, 0.0),
        Quat::from_rotation_y(0.5),
        Vec3::ONE,
    );
    // The ball takes the meshlet path, so the routes' buckets write the target too.
    let sphere = s.assets.insert_mesh(
        "ball",
        common::with_meshlets(concordia_assets::shapes::sphere(0.65, 48, 24)),
    );
    let id = s.entity(Vec3::new(1.2, 0.7, 0.3), Quat::IDENTITY, Vec3::ONE);
    s.world
        .insert(
            id,
            concordia_assets::MeshRenderer {
                mesh: sphere,
                material: ball,
                ..Default::default()
            },
        )
        .unwrap();
    s.sun(Vec3::new(-0.3, -1.0, -0.4), 20_000.0);
    s.camera(
        Vec3::new(0.0, 4.0, 6.0),
        Vec3::new(0.0, 0.3, 0.0),
        Camera {
            msaa: Msaa::Off,
            ..Camera::reference()
        },
    );
    s
}

fn prepass(r: &mut Renderer, s: &mut Scene) -> concordia_render::PrepassImage {
    r.set_prepass_readback(true);
    let _ = s.render(r, W, H);
    let target = r.read_prepass().expect("the prepass was read back").clone();
    r.set_prepass_readback(false);
    target
}

#[test]
fn prepass_normals_match_forward_shading_normals_on_simple_shapes() {
    let Some(mut r) = renderer() else { return };
    let mut s = scene();
    let view = s.render_mode(&mut r, W, H, ViewMode::normals);
    let target = prepass(&mut r, &mut s);
    common::prepass::assert_normals_match(&target, &view, 1.0, 0.99);
}

#[test]
fn prepass_roughness_matches_the_material() {
    let Some(mut r) = renderer() else { return };
    let mut s = scene();
    let view = s.render_mode(&mut r, W, H, ViewMode::roughness_metallic);
    let target = prepass(&mut r, &mut s);
    common::prepass::assert_roughness_matches(&target, &view, 0.99);
}

/// The mesh-shader and the compute-indirect routes write the same target, byte for byte.
#[test]
fn prepass_normals_agree_across_draw_paths() {
    let targets: Vec<_> = meshlet_renderers()
        .into_iter()
        .map(|mut r| {
            let target = prepass(&mut r, &mut scene());
            assert_eq!(
                r.stats().raster_path,
                common::meshlet_path(&r),
                "the ball takes meshlets"
            );
            target
        })
        .collect();
    if let [a, b] = targets.as_slice() {
        assert_eq!(a.raw, b.raw, "both routes write the same prepass");
    }
}

/// The `prepass_normals` view shows the target: on the shapes, it is the `normals` view.
#[test]
fn the_prepass_normals_view_shows_the_target() {
    let Some(mut r) = renderer() else { return };
    let mut s = scene();
    let normals = s.render_mode(&mut r, W, H, ViewMode::normals);
    let shown = s.render_mode(&mut r, W, H, ViewMode::prepass_normals);
    let differing = normals
        .rgba
        .chunks(4)
        .zip(shown.rgba.chunks(4))
        .filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 3))
        .count();
    assert!(
        differing * 100 < normals.rgba.len() / 4,
        "{differing} pixels differ"
    );
}

/// A masked screen (alpha 0 or 1 in a 2 × 2 checker, cutoff 0.5), as a texture or a shader graph
/// driving its alpha (ADR-0386); the graph also drives its roughness to 0.15.
fn checker_screen(s: &mut Scene, graph: bool) -> concordia_assets::AssetRef {
    let mut m = match graph {
        true => concordia_assets::read_material(
            r#"(
            nodes: { "surface": Slab((base_color: (0.6, 0.5, 0.4, 1.0), roughness: 0.8)) },
            root: "surface",
            alpha_mode: Mask(cutoff: 0.5),
            shader: (
                nodes: { "cells": (op: "pattern.checker", inputs: {"scale": Value(Float(2.0))}) },
                drives: {
                    "surface.base_color": Link("cells", "out"),
                    "surface.roughness": Value(Float(0.15)),
                },
            ),
        )"#,
        )
        .unwrap(),
        false => {
            let texels: Vec<u8> = (0..8 * 8)
                .flat_map(|i| {
                    let (x, y) = (i % 8, i / 8);
                    [255, 255, 255, if (x < 4) != (y < 4) { 255 } else { 0 }]
                })
                .collect();
            let t = s.assets.insert_texture(
                "checker",
                concordia_assets::TextureData {
                    width: 8,
                    height: 8,
                    format: concordia_assets::TextureFormat::Rgba8Srgb,
                    mips: vec![texels],
                },
            );
            concordia_assets::Material {
                alpha_mode: concordia_assets::AlphaMode::Mask { cutoff: 0.5 },
                ..concordia_assets::Material::from_slab(concordia_assets::Slab {
                    base_color: [0.6, 0.5, 0.4, 1.0],
                    base_color_texture: Some(t),
                    roughness: 0.8,
                    ..Default::default()
                })
            }
        }
    };
    m.cull = concordia_assets::FaceCull::Disabled;
    s.material(
        if graph {
            "graph screen"
        } else {
            "texture screen"
        },
        m,
    )
}

/// A ground and, facing the camera in front of it, a 4 m masked `screen`.
fn screen_scene(graph: bool) -> Scene {
    let mut s = Scene::new();
    let ground = s.material(
        "ground",
        M1 {
            base_color: [0.6, 0.5, 0.4, 1.0],
            roughness: 0.9,
            ..M1::default()
        },
    );
    s.mesh(
        "plane",
        ground,
        Vec3::ZERO,
        Quat::IDENTITY,
        Vec3::splat(30.0),
    );
    let screen = checker_screen(&mut s, graph);
    s.mesh(
        "plane",
        screen,
        Vec3::new(0.0, 1.5, 0.0),
        Quat::from_rotation_arc(Vec3::Y, Vec3::Z),
        Vec3::splat(4.0),
    );
    s.sun(Vec3::new(-0.3, -1.0, -0.4), 20_000.0);
    s.camera(
        Vec3::new(0.0, 3.0, 6.0),
        Vec3::new(0.0, 1.0, 0.0),
        Camera {
            msaa: Msaa::Off,
            ..Camera::reference()
        },
    );
    s
}

/// The prepass cuts a shader graph's holes where forward does (the ground shows through, its
/// normals in the target) and takes the graph's roughness (ADR-0386).
#[test]
fn the_prepass_agrees_with_forward_on_a_graph_masked_surface() {
    let Some(mut r) = renderer() else { return };
    let mut s = screen_scene(true);
    let normals = s.render_mode(&mut r, W, H, ViewMode::normals);
    let roughness = s.render_mode(&mut r, W, H, ViewMode::roughness_metallic);
    let target = prepass(&mut r, &mut s);
    common::prepass::assert_normals_match(&target, &normals, 1.0, 0.99);
    common::prepass::assert_roughness_matches(&target, &roughness, 0.99);
}

/// Meshlet balls seen only through a masked screen's holes, with virtual shadow maps (the depth
/// prepass feeds the HZB): occlusion culling keeps them, as with it off, whether a texture or a
/// shader graph cuts the holes (ADR-0386).
#[test]
fn the_depth_prepass_leaves_holes_where_forward_discards() {
    for mut r in common::meshlet_renderers() {
        r.set_shadows(concordia_render::vsm::ShadowTechnique::vsm);
        for graph in [false, true] {
            let mut s = screen_scene(graph);
            let ball = s.assets.insert_mesh(
                "ball",
                common::with_meshlets(concordia_assets::shapes::sphere(0.5, 48, 24)),
            );
            let stone = s.material(
                "stone",
                M1 {
                    base_color: [0.9, 0.2, 0.1, 1.0],
                    roughness: 0.5,
                    ..M1::default()
                },
            );
            for i in 0..5 {
                let id = s.entity(
                    Vec3::new(-1.6 + 0.8 * i as f32, 1.5, -1.5),
                    Quat::IDENTITY,
                    Vec3::ONE,
                );
                s.world
                    .insert(
                        id,
                        concordia_assets::MeshRenderer {
                            mesh: ball.clone(),
                            material: stone.clone(),
                            cast_shadows: false,
                            ..Default::default()
                        },
                    )
                    .unwrap();
            }
            let sun = s
                .world
                .entity_ids_sorted()
                .into_iter()
                .find(|&e| {
                    s.world
                        .get::<concordia_render::DirectionalLight>(e)
                        .is_some()
                })
                .unwrap();
            let mut light = s
                .world
                .get::<concordia_render::DirectionalLight>(sun)
                .unwrap()
                .clone();
            light.shadows = Some(Default::default());
            s.world.insert(sun, light).unwrap();
            r.set_culling(concordia_render::Culling {
                occlusion: false,
                ..Default::default()
            });
            let off = s.render(&mut r, W, H);
            if r.stats().shadows.technique != concordia_render::vsm::ShadowTechnique::vsm {
                println!("skipped: no virtual shadow maps on this device");
                return;
            }
            r.set_culling(concordia_render::Culling::default());
            for frame in 0..2 {
                let on = s.render(&mut r, W, H);
                let lost = common::differing(&off, &on, 8);
                assert!(
                    lost < 10,
                    "graph {graph}, frame {frame}: {lost} pixels differ with occlusion on"
                );
            }
        }
    }
}
