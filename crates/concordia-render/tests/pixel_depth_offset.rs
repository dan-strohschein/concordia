//! Pixel Depth Offset (M21 21.71, ADR-0505): a material's drive pushes its pixels' depth away
//! from the camera. A sphere impostor drawn on a flat quad writes the sphere's depth: the depth
//! read back matches the analytic sphere, and a surface between the quad and the sphere's back
//! hides the sphere's rim but not its middle.

mod common;

use common::{Scene, grid, renderer};
use concordia_assets::{AssetRef, Material, MeshRenderer, read_material};
use concordia_core::math::{Quat, Vec3};
use concordia_render::{Camera, Image, Msaa, PrepassImage, Renderer, Tonemap};

const W: u32 = 96;
const H: u32 = 96;
/// The camera's distance from the impostor's quad (on z = 0, facing it).
const EYE: f32 = 5.0;
/// The impostor's quad's side, and so its sphere's diameter.
const SIDE: f32 = 4.0;

/// An unlit slab of `color`, its depth pushed by `pdo` (a node list whose `pdo` node is it).
fn material(color: &str, pdo: Option<&str>) -> Material {
    let shader = pdo.map_or(String::new(), |nodes| {
        format!(
            r#"shader: (nodes: {{ {nodes} }}, drives: {{ "pixel.depth_offset": Link("pdo", "out") }}),"#
        )
    });
    read_material(&format!(
        r#"(
    nodes: {{ "surface": Slab((base_color: {color})) }},
    root: "surface",
    unlit: true,
    {shader}
)"#
    ))
    .expect("a material")
}

/// A sphere of radius `SIDE / 2` behind the quad, touching it at its centre: the depth offset at
/// object point (x, y) of the unit quad is r (1 − √(1 − ρ²)) with ρ = 2 |(x, y)|.
const SPHERE: &str = r#"
    "p": (op: "input.object_position"),
    "s": (op: "vector.split", inputs: {"v": Link("p", "out")}),
    "xx": (op: "math.mul", inputs: {"a": Link("s", "x"), "b": Link("s", "x")}),
    "yy": (op: "math.mul", inputs: {"a": Link("s", "y"), "b": Link("s", "y")}),
    "r2": (op: "math.add", inputs: {"a": Link("xx", "out"), "b": Link("yy", "out")}),
    "q": (op: "math.mul", inputs: {"a": Link("r2", "out"), "b": Value(Float(4.0))}),
    "rest": (op: "math.sub", inputs: {"a": Value(Float(1.0)), "b": Link("q", "out")}),
    "sq": (op: "math.sqrt", inputs: {"x": Link("rest", "out")}),
    "cap": (op: "math.sub", inputs: {"a": Value(Float(1.0)), "b": Link("sq", "out")}),
    "pdo": (op: "math.mul", inputs: {"a": Link("cap", "out"), "b": Value(Float(2.0))}),
"#;

/// The sphere's depth behind the quad at ρ (its radius `SIDE / 2`).
fn sphere_offset(rho: f32) -> f32 {
    SIDE / 2.0 * (1.0 - (1.0 - rho * rho).max(0.0).sqrt())
}

/// A scene with a camera `EYE` in front of the origin, looking down −z.
fn scene() -> Scene {
    let mut s = Scene::new();
    s.camera(
        Vec3::new(0.0, 0.0, EYE),
        Vec3::ZERO,
        Camera {
            msaa: Msaa::Off,
            tonemap: Tonemap::Linear,
            ..Camera::reference()
        },
    );
    s
}

/// Places a `side`-wide quad facing the camera at depth `z` with `material`.
fn quad(s: &mut Scene, material: AssetRef, z: f32, side: f32) {
    let mesh = s.assets.insert_mesh("quad", grid(1));
    let id = s.entity(Vec3::new(0.0, 0.0, z), Quat::IDENTITY, Vec3::splat(side));
    let renderer = MeshRenderer {
        mesh,
        material,
        ..Default::default()
    };
    s.world.insert(id, renderer).unwrap();
}

/// Renders `s` with the prepass read back.
fn render(r: &mut Renderer, s: &mut Scene) -> (Image, PrepassImage) {
    r.set_prepass_readback(true);
    let image = s.render(r, W, H);
    let prepass = r.read_prepass().expect("the prepass was read back").clone();
    r.set_prepass_readback(false);
    (image, prepass)
}

/// The prepass depth at the centre row's column `x`.
fn depth_at(p: &PrepassImage, x: u32) -> f32 {
    assert_eq!(p.depth.len(), (W * H) as usize, "the depth was read back");
    p.depth[((H / 2) * W + x) as usize]
}

/// A plain quad at depth `z` alone: its prepass.
fn plain(r: &mut Renderer, z: f32) -> PrepassImage {
    let mut s = scene();
    let m = s.material("plain", material("(1.0, 1.0, 1.0, 1.0)", None));
    quad(&mut s, m, z, SIDE);
    render(r, &mut s).1
}

/// The device depth's view depth, from two plain quads' (reverse-Z perspective: depth = a + b / d).
struct ViewDepth {
    a: f32,
    b: f32,
}

impl ViewDepth {
    fn of(near: f32, far: f32) -> Self {
        let b = (near - far) / (1.0 / EYE - 1.0 / (EYE + 1.0));
        Self {
            a: near - b / EYE,
            b,
        }
    }

    fn distance(&self, depth: f32) -> f32 {
        self.b / (depth - self.a)
    }
}

/// The quad's extent along the centre row (its centre and half-width in pixels).
fn extent(p: &PrepassImage) -> (f32, f32) {
    let row = (H / 2) * W;
    let covered: Vec<u32> = (0..W).filter(|&x| p.covered[(row + x) as usize]).collect();
    let (lo, hi) = (covered[0] as f32, (covered[covered.len() - 1] + 1) as f32);
    ((lo + hi) / 2.0, (hi - lo) / 2.0)
}

#[test]
fn a_sphere_impostor_writes_the_sphere_s_depth() {
    let Some(mut r) = renderer() else { return };
    let at = ViewDepth::of(depth_at(&plain(&mut r, 0.0), W / 2), {
        let p = plain(&mut r, -1.0);
        depth_at(&p, W / 2)
    });
    let flat = plain(&mut r, 0.0);
    let (centre, half) = extent(&flat);
    assert!(half > 20.0, "the quad spans {half} pixels each side");
    let mut s = scene();
    let m = s.material("impostor", material("(0.0, 1.0, 0.0, 1.0)", Some(SPHERE)));
    quad(&mut s, m, 0.0, SIDE);
    let (_, p) = render(&mut r, &mut s);
    let mut checked = 0;
    for x in 0..W {
        let rho = ((x as f32 + 0.5 - centre) / half).abs();
        if rho > 0.85 {
            continue;
        }
        // Within the pixel's footprint of ρ (the offset is steep near the rim).
        let step = 0.5 / half;
        let (lo, hi) = (
            sphere_offset((rho - step).max(0.0)),
            sphere_offset(rho + step),
        );
        let got = at.distance(depth_at(&p, x)) - EYE;
        assert!(
            got > lo - 0.02 && got < hi + 0.02,
            "column {x} (ρ {rho:.3}): pushed {got:.4} m, the sphere is {lo:.4}–{hi:.4} m behind"
        );
        // Never nearer than the quad itself.
        assert!(depth_at(&p, x) <= depth_at(&flat, x) + 1e-7, "column {x}");
        checked += 1;
    }
    assert!(checked > 30, "{checked} columns checked");
}

#[test]
fn a_surface_behind_the_quad_hides_the_sphere_s_rim_only() {
    let Some(mut r) = renderer() else { return };
    let (centre, half) = extent(&plain(&mut r, 0.0));
    let mut s = scene();
    let impostor = s.material("impostor", material("(0.0, 1.0, 0.0, 1.0)", Some(SPHERE)));
    let wall = s.material("wall", material("(1.0, 0.0, 0.0, 1.0)", None));
    // The wall stands 0.6 m behind the quad: the sphere is behind it where ρ > 0.714.
    quad(&mut s, impostor, 0.0, SIDE);
    quad(&mut s, wall, -0.6, SIDE * 2.0);
    let (image, _) = render(&mut r, &mut s);
    let column = |rho: f32| (centre + rho * half) as u32;
    let seen = |x: u32| {
        let [r, g, _, _] = common::pixel(&image, x, H / 2);
        match g > r {
            true => "sphere",
            false => "wall",
        }
    };
    for rho in [0.0, 0.3, 0.6] {
        assert_eq!(
            seen(column(rho)),
            "sphere",
            "ρ {rho}: the sphere is in front"
        );
    }
    for rho in [0.8, 0.9] {
        assert_eq!(seen(column(rho)), "wall", "ρ {rho}: the wall hides the rim");
    }
    // Without the offset the quad hides the wall everywhere it covers.
    let mut s = scene();
    let flat = s.material("flat", material("(0.0, 1.0, 0.0, 1.0)", None));
    let wall = s.material("wall", material("(1.0, 0.0, 0.0, 1.0)", None));
    quad(&mut s, flat, 0.0, SIDE);
    quad(&mut s, wall, -0.6, SIDE * 2.0);
    let (image, _) = render(&mut r, &mut s);
    let [red, green, _, _] = common::pixel(&image, column(0.9), H / 2);
    assert!(green > red, "the flat quad covers the wall at ρ 0.9");
}
