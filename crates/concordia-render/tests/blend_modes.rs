//! Material blend modes and render state (M21 21.12): additive and premultiplied blending over the
//! opaque scene, face culling and depth test / write control, each checked against an opaque quad
//! of the colour the composite should have; one forward pipeline per state combination in use.

mod common;

use std::f32::consts::FRAC_PI_2;

use common::{Scene, renderer};
use concordia_assets::{AlphaMode, AssetRef, DepthWrite, FaceCull, Material, Slab};
use concordia_core::math::{Quat, Vec3};
use concordia_render::vsm::ShadowTechnique;
use concordia_render::{Camera, Image, Msaa, Projection, Renderer, Tonemap};

const SIZE: u32 = 96;
/// The centre patch the foreground quad covers.
const CENTRE: (u32, u32, u32, u32) = (SIZE / 2 - 6, SIZE / 2 - 6, SIZE / 2 + 6, SIZE / 2 + 6);
const GREY: [f32; 3] = [0.2, 0.2, 0.2];

/// An unlit metal slab (shown exactly as `color`) of opacity `alpha`, drawn as `mode`.
fn unlit(color: [f32; 3], alpha: f32, mode: AlphaMode) -> Material {
    Material {
        alpha_mode: mode,
        unlit: true,
        ..Material::from_slab(Slab {
            base_color: [color[0], color[1], color[2], alpha],
            metallic: 1.0,
            ..Slab::default()
        })
    }
}

fn opaque(color: [f32; 3]) -> Material {
    unlit(color, 1.0, AlphaMode::Opaque)
}

/// Facing +Z, toward the camera (the plane mesh faces +Y).
fn facing_camera() -> Quat {
    Quat::from_rotation_x(FRAC_PI_2)
}

/// Facing −Z, away from the camera.
fn facing_away() -> Quat {
    Quat::from_rotation_x(-FRAC_PI_2)
}

/// Exposure 1 and a linear tone map, so equal radiance gives equal pixels.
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

/// A grey backdrop filling the view at z = 0, seen from +Z.
fn backdrop() -> Scene {
    let mut s = Scene::new();
    let grey = s.material("backdrop", opaque(GREY));
    s.mesh("plane", grey, Vec3::ZERO, facing_camera(), Vec3::splat(4.0));
    s.camera(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, camera());
    s
}

/// A unit quad of `material` at depth `z`, turned by `rotation`.
fn quad(s: &mut Scene, name: &str, material: Material, z: f32, rotation: Quat) {
    let m = s.material(name, material);
    s.mesh("plane", m, Vec3::new(0.0, 0.0, z), rotation, Vec3::ONE);
}

/// The backdrop with `quads` (name, material, depth) facing the camera in front of it.
fn render_quads(r: &mut Renderer, quads: &[(&str, Material, f32)]) -> Image {
    let mut s = backdrop();
    for (name, material, z) in quads {
        quad(&mut s, name, material.clone(), *z, facing_camera());
    }
    s.render(r, SIZE, SIZE)
}

/// What the backdrop shows with an opaque quad of `color` in front: the expected composite.
fn expected(r: &mut Renderer, color: [f32; 3]) -> Image {
    render_quads(r, &[("expected", opaque(color), 1.0)])
}

fn mean_rgb(image: &Image) -> [f32; 3] {
    let (x0, y0, x1, y1) = CENTRE;
    let mut sum = [0.0f32; 3];
    for y in y0..y1 {
        for x in x0..x1 {
            let p = common::pixel(image, x, y);
            (0..3).for_each(|c| sum[c] += f32::from(p[c]));
        }
    }
    sum.map(|v| v / ((x1 - x0) * (y1 - y0)) as f32)
}

/// The centre patches of `actual` and `expected` agree within 2 of 255 per channel.
fn assert_matches(what: &str, actual: &Image, expected: &Image) {
    let (a, e) = (mean_rgb(actual), mean_rgb(expected));
    assert!(
        (0..3).all(|c| (a[c] - e[c]).abs() <= 2.0),
        "{what}: centre {a:?}, expected {e:?}"
    );
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + b[i])
}

fn scale(a: [f32; 3], k: f32) -> [f32; 3] {
    a.map(|v| v * k)
}

/// Writes `image` under `target/m21/21.12/` when `CONCORDIA_SCREENSHOTS=1`.
fn screenshot(name: &str, image: &Image) {
    common::screenshot("21.12", name, image);
}

/// An additive quad brightens what is behind it by colour × alpha, and two of them add up
/// whatever their order: it neither occludes nor writes depth.
#[test]
fn additive_adds_to_what_is_behind() {
    let Some(mut r) = renderer() else {
        return;
    };
    let red = [0.5, 0.1, 0.0];
    let full = render_quads(
        &mut r,
        &[("add", unlit(red, 1.0, AlphaMode::Additive), 1.0)],
    );
    assert_matches("additive", &full, &expected(&mut r, add(GREY, red)));
    let half = render_quads(
        &mut r,
        &[("half", unlit(red, 0.5, AlphaMode::Additive), 1.0)],
    );
    assert_matches(
        "additive at alpha 0.5",
        &half,
        &expected(&mut r, add(GREY, scale(red, 0.5))),
    );
    let blue = [0.0, 0.1, 0.4];
    let two = render_quads(
        &mut r,
        &[
            ("near", unlit(red, 1.0, AlphaMode::Additive), 1.5),
            ("far", unlit(blue, 1.0, AlphaMode::Additive), 1.0),
        ],
    );
    assert_matches(
        "two additive quads",
        &two,
        &expected(&mut r, add(add(GREY, red), blue)),
    );
    screenshot("additive", &two);
}

/// A premultiplied quad adds its colour as it is and dims what is behind by 1 − alpha, unlike
/// `Blend`, which scales its colour by alpha.
#[test]
fn premultiplied_composites_over() {
    let Some(mut r) = renderer() else {
        return;
    };
    let color = [0.3, 0.1, 0.0];
    let premul = render_quads(
        &mut r,
        &[("premul", unlit(color, 0.5, AlphaMode::Premultiplied), 1.0)],
    );
    assert_matches(
        "premultiplied",
        &premul,
        &expected(&mut r, add(scale(GREY, 0.5), color)),
    );
    let blend = render_quads(
        &mut r,
        &[("blend", unlit(color, 0.5, AlphaMode::Blend), 1.0)],
    );
    assert_matches(
        "blend",
        &blend,
        &expected(&mut r, add(scale(GREY, 0.5), scale(color, 0.5))),
    );
    // Alpha 0 is pure addition, the premultiplied way to glow.
    let glow = render_quads(
        &mut r,
        &[("glow", unlit(color, 0.0, AlphaMode::Premultiplied), 1.0)],
    );
    assert_matches(
        "premultiplied glow",
        &glow,
        &expected(&mut r, add(GREY, color)),
    );
    screenshot("premultiplied", &premul);
    screenshot("blend", &blend);
}

fn mul(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| a[i] * b[i])
}

/// A modulating quad multiplies what is behind by `lerp(1, colour, alpha)` (Unreal's Modulate):
/// alpha 0 leaves it, two multiply in either order, and a lit one is shaded unlit.
#[test]
fn modulate_multiplies_what_is_behind() {
    let Some(mut r) = renderer() else {
        return;
    };
    let tint = [0.5, 0.25, 1.0];
    let full = render_quads(
        &mut r,
        &[("mul", unlit(tint, 1.0, AlphaMode::Modulate), 1.0)],
    );
    assert_matches("modulate", &full, &expected(&mut r, mul(GREY, tint)));
    let half = render_quads(
        &mut r,
        &[("half", unlit(tint, 0.5, AlphaMode::Modulate), 1.0)],
    );
    let faded = [0.75, 0.625, 1.0];
    assert_matches(
        "modulate at alpha 0.5",
        &half,
        &expected(&mut r, mul(GREY, faded)),
    );
    let none = render_quads(
        &mut r,
        &[("none", unlit(tint, 0.0, AlphaMode::Modulate), 1.0)],
    );
    assert_matches("modulate at alpha 0", &none, &expected(&mut r, GREY));
    let other = [1.0, 0.5, 0.5];
    let two = render_quads(
        &mut r,
        &[
            ("near", unlit(tint, 1.0, AlphaMode::Modulate), 1.5),
            ("far", unlit(other, 1.0, AlphaMode::Modulate), 1.0),
        ],
    );
    assert_matches(
        "two modulating quads",
        &two,
        &expected(&mut r, mul(mul(GREY, tint), other)),
    );
    let lit = Material {
        unlit: false,
        ..unlit(tint, 1.0, AlphaMode::Modulate)
    };
    let shaded = render_quads(&mut r, &[("lit", lit, 1.0)]);
    assert_matches("a lit modulate is unlit", &shaded, &full);
    screenshot("modulate", &two);
}

/// Back faces show only when culling is off; front culling hides the faces toward the camera.
#[test]
fn cull_modes_pick_the_faces_drawn() {
    let Some(mut r) = renderer() else {
        return;
    };
    let green = [0.1, 0.6, 0.1];
    let plain = backdrop().render(&mut r, SIZE, SIZE);
    let shown = expected(&mut r, green);
    let cases = [
        (FaceCull::Back, facing_camera(), true),
        (FaceCull::Back, facing_away(), false),
        (FaceCull::Disabled, facing_away(), true),
        (FaceCull::Disabled, facing_camera(), true),
        (FaceCull::Front, facing_camera(), false),
        (FaceCull::Front, facing_away(), true),
    ];
    for (i, (cull, rotation, visible)) in cases.into_iter().enumerate() {
        let mut s = backdrop();
        let material = Material {
            cull,
            ..opaque(green)
        };
        quad(&mut s, &format!("cull{i}"), material, 1.0, rotation);
        let image = s.render(&mut r, SIZE, SIZE);
        let want = if visible { &shown } else { &plain };
        assert_matches(&format!("{cull:?}, visible {visible}"), &image, want);
    }
}

/// With depth testing off a surface behind an occluder draws over it (opaque or blended), under
/// CSM and under VSM (whose depth prepass such surfaces skip).
#[test]
fn depth_test_off_draws_over_occluders() {
    for technique in [ShadowTechnique::csm, ShadowTechnique::vsm] {
        let Some(mut r) = renderer() else {
            return;
        };
        r.set_shadows(technique);
        let red = [0.7, 0.1, 0.1];
        let cyan = [0.1, 0.5, 0.6];
        let occluded = |test: bool, mode: AlphaMode| {
            vec![
                ("occluder", opaque(red), 2.0),
                (
                    "hidden",
                    Material {
                        depth_test: test,
                        ..unlit(cyan, 1.0, mode)
                    },
                    1.0,
                ),
            ]
        };
        let tested = render_quads(&mut r, &occluded(true, AlphaMode::Opaque));
        assert_matches(
            &format!("{technique:?}: tested"),
            &tested,
            &expected(&mut r, red),
        );
        let over = render_quads(&mut r, &occluded(false, AlphaMode::Opaque));
        assert_matches(
            &format!("{technique:?}: untested opaque"),
            &over,
            &expected(&mut r, cyan),
        );
        let blended = render_quads(&mut r, &occluded(false, AlphaMode::Blend));
        assert_matches(
            &format!("{technique:?}: untested blended"),
            &blended,
            &expected(&mut r, cyan),
        );
    }
}

/// An opaque quad that writes no depth lets a translucent surface behind it (drawn later) through;
/// one that writes depth hides it.
#[test]
fn depth_write_off_lets_later_surfaces_through() {
    let Some(mut r) = renderer() else {
        return;
    };
    let red = [0.7, 0.1, 0.1];
    let blue = [0.0, 0.1, 0.4];
    let unwritten = Material {
        depth_write: DepthWrite::Off,
        ..opaque(red)
    };
    // The additive quad sits behind the red one; red wrote no depth, so it still adds.
    let image = render_quads(
        &mut r,
        &[
            ("unwritten", unwritten, 1.5),
            ("behind", unlit(blue, 1.0, AlphaMode::Additive), 1.0),
        ],
    );
    assert_matches("depth unwritten", &image, &expected(&mut r, add(red, blue)));
    let written = render_quads(
        &mut r,
        &[
            ("written", opaque(red), 1.5),
            ("behind2", unlit(blue, 1.0, AlphaMode::Additive), 1.0),
        ],
    );
    assert_matches("depth written", &written, &expected(&mut r, red));
}

/// Forward pipelines are cached per state combination: many materials sharing two states make
/// two pipelines' worth, and one new state adds exactly its own.
#[test]
fn one_forward_pipeline_per_state_in_use() {
    let Some(mut r) = renderer() else {
        return;
    };
    let mut s = backdrop();
    for i in 0..12 {
        let mode = match i % 2 {
            0 => AlphaMode::Opaque,
            _ => AlphaMode::Additive,
        };
        let shade = 0.05 * i as f32;
        quad(
            &mut s,
            &format!("q{i}"),
            unlit([shade, 0.2, 0.3], 1.0, mode),
            0.1 * i as f32,
            facing_camera(),
        );
    }
    s.render(&mut r, SIZE, SIZE);
    let first = r.forward_pipelines();
    s.render(&mut r, SIZE, SIZE);
    assert_eq!(r.forward_pipelines(), first, "a second frame makes none");
    for i in 12..24 {
        quad(
            &mut s,
            &format!("q{i}"),
            unlit([0.1, 0.2, 0.3], 1.0, AlphaMode::Additive),
            0.05 * i as f32,
            facing_camera(),
        );
    }
    s.render(&mut r, SIZE, SIZE);
    assert_eq!(
        r.forward_pipelines(),
        first,
        "more materials of the same states"
    );
    let premul: AssetRef = s.material(
        "premul",
        unlit([0.1, 0.1, 0.1], 0.5, AlphaMode::Premultiplied),
    );
    s.mesh(
        "plane",
        premul,
        Vec3::new(0.0, 0.0, 2.5),
        facing_camera(),
        Vec3::ONE,
    );
    s.render(&mut r, SIZE, SIZE);
    assert_eq!(
        r.forward_pipelines(),
        first + 1,
        "premultiplied is a new state"
    );
    quad(
        &mut s,
        "blend",
        unlit([0.2, 0.1, 0.1], 0.5, AlphaMode::Blend),
        2.55,
        facing_camera(),
    );
    s.render(&mut r, SIZE, SIZE);
    assert_eq!(
        r.forward_pipelines(),
        first + 1,
        "blend shares premultiplied's pipeline (the same blend factors)"
    );
    quad(
        &mut s,
        "two-sided",
        Material {
            cull: FaceCull::Disabled,
            ..opaque([0.3, 0.3, 0.3])
        },
        2.6,
        facing_camera(),
    );
    s.render(&mut r, SIZE, SIZE);
    assert_eq!(
        r.forward_pipelines(),
        first + 2,
        "a new cull state adds one"
    );
}

/// Lit, over nothing: an additive quad at alpha 1 and a premultiplied one (alpha 0, so nothing
/// behind is dimmed) show the same lit surface as an opaque quad, so the lit path scales or
/// keeps the shading as each mode says.
#[test]
fn lit_translucent_modes_match_the_opaque_surface() {
    let Some(mut r) = renderer() else {
        return;
    };
    let lit = |alpha: f32, mode: AlphaMode| Material {
        alpha_mode: mode,
        ..Material::from_slab(Slab {
            base_color: [0.6, 0.4, 0.2, alpha],
            roughness: 0.5,
            ..Slab::default()
        })
    };
    let mut shot = |name: &str, material: Material| {
        let mut s = Scene::new();
        quad(&mut s, name, material, 1.0, facing_camera());
        s.sun(Vec3::new(0.3, -0.4, -1.0), 3.0);
        s.camera(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, camera());
        s.render(&mut r, SIZE, SIZE)
    };
    let opaque = shot("lit-opaque", lit(1.0, AlphaMode::Opaque));
    assert!(mean_rgb(&opaque)[0] > 20.0, "the sun lights the quad");
    let additive = shot("lit-additive", lit(1.0, AlphaMode::Additive));
    assert_matches("lit additive", &additive, &opaque);
    let premul = shot("lit-premul", lit(0.0, AlphaMode::Premultiplied));
    assert_matches("lit premultiplied", &premul, &opaque);
}
