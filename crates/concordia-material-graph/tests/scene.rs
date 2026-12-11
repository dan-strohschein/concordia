//! Scene reads (M21 21.15): the pixel's place on the screen, the scene colour behind it and the
//! opaque depth, on the CPU through a `SceneSource`; what a program reads; the vertex stage
//! refuses them.

mod support;

use std::collections::BTreeMap;

use concordia_graph::{Input, Literal, Node};
use concordia_material_graph::{
    NoScene, SceneReads, SceneSource, ShaderIn, ShaderProgram, WORLD_POSITION_OFFSET,
};
use support::{compile, f, graph, link, node, point, targets};

/// Near and far planes of the test projection.
const NEAR: f32 = 0.1;
const FAR: f32 = 100.0;

/// The reverse-Z projection's depth terms: clip z = A·z_view + B, clip w = −z_view.
const A: f32 = NEAR / (FAR - NEAR);
const B: f32 = NEAR * FAR / (FAR - NEAR);

/// The device depth of a point `d` metres ahead of the camera.
fn device(d: f32) -> f32 {
    (B - A * d) / d
}

/// The colour is the screen point (blue 0.5); the opaque scene is 5 m away at the left edge,
/// 15 m at the right.
struct Ramp;

impl SceneSource for Ramp {
    fn color(&self, uv: [f32; 2]) -> [f32; 3] {
        [uv[0], uv[1], 0.5]
    }
    fn depth(&self, uv: [f32; 2]) -> f32 {
        device(5.0 + 10.0 * uv[0])
    }
}

/// A pixel at (320, 120) of 640×480 (screen point (0.5, 0.25)) on a surface 4 m ahead of a camera
/// at the origin looking down −z, with the test projection.
fn on_screen() -> ShaderIn {
    let mut inv_projection = concordia_material_graph::IDENTITY4;
    inv_projection[2] = [0.0, 0.0, 0.0, 1.0 / B];
    inv_projection[3] = [0.0, 0.0, -1.0, A / B];
    ShaderIn {
        pixel: [320.0, 120.0],
        viewport: [640.0, 480.0],
        world: [0.0, 0.0, -4.0],
        view_matrix: concordia_material_graph::IDENTITY4,
        inv_view_matrix: concordia_material_graph::IDENTITY4,
        inv_projection,
        ..point([0.0, 0.0])
    }
}

/// The two-wide ops: the pixel's place.
const TWO_WIDE: [&str; 2] = ["scene.screen_uv", "scene.pixel_position"];

/// `op` (with `inputs`) as node `out`, three wide: its x and y, or its number splatted.
fn widened(op: &str, inputs: &[(&str, Input)]) -> Vec<(&'static str, Node)> {
    let mut nodes = vec![("r", node(op, inputs))];
    if TWO_WIDE.contains(&op) {
        nodes.push(("s", node("vector.split", &[("v", link("r", "out"))])));
        let xy = [("x", link("s", "x")), ("y", link("s", "y"))];
        nodes.push(("out", node("vector.combine", &xy)));
    } else {
        let add = [("a", link("r", "out")), ("b", f(0.0))];
        nodes.push(("out", node("math.add", &add)));
    }
    nodes
}

/// The pin of [`widened`]'s `out` node.
fn out_pin(op: &str) -> &'static str {
    if TWO_WIDE.contains(&op) { "xyz" } else { "out" }
}

/// `op` (with `inputs`) driving the emissive colour, evaluated at `at` over `scene`.
fn read(op: &str, inputs: &[(&str, Input)], at: &ShaderIn, scene: &dyn SceneSource) -> [f32; 4] {
    let drives = [("surface.emissive", link("out", out_pin(op)))];
    let g = graph(&widened(op, inputs), &drives);
    compile(&g)
        .eval_in(at, &|_, _| [1.0; 4], scene)
        .into_iter()
        .find(|d| d.target == "surface.emissive")
        .expect("the drive")
        .value
        .c
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

fn v2(x: [f32; 2]) -> Input {
    Input::Value(Literal::Vec2(x))
}

#[test]
fn the_pixel_s_place_reads_the_context() {
    let at = on_screen();
    let uv = read("scene.screen_uv", &[], &at, &Ramp);
    assert!(close(uv[0], 0.5) && close(uv[1], 0.25), "{uv:?}");
    let px = read("scene.pixel_position", &[], &at, &Ramp);
    assert!(close(px[0], 320.0) && close(px[1], 120.0), "{px:?}");
    let d = read("scene.pixel_depth", &[], &at, &Ramp);
    assert!(close(d[0], 4.0), "{d:?}");
}

/// SceneColor reads the pixel's own point by default, moved by `offset` (refraction), or `uv`.
#[test]
fn scene_color_reads_behind_the_pixel_with_an_offset() {
    let at = on_screen();
    let c = read("scene.color", &[], &at, &Ramp);
    assert!(
        close(c[0], 0.5) && close(c[1], 0.25) && close(c[2], 0.5),
        "{c:?}"
    );
    let c = read("scene.color", &[("offset", v2([0.1, -0.05]))], &at, &Ramp);
    assert!(close(c[0], 0.6) && close(c[1], 0.2), "{c:?}");
    let c = read("scene.color", &[("uv", v2([0.9, 0.7]))], &at, &Ramp);
    assert!(close(c[0], 0.9) && close(c[1], 0.7), "{c:?}");
}

/// SceneDepth is the opaque scene's linear view depth (the device depth through the inverse
/// projection); DepthFade the gap to it over `distance`, saturated.
#[test]
fn scene_depth_is_linear_and_depth_fade_saturates_the_gap() {
    let at = on_screen();
    let d = read("scene.depth", &[], &at, &Ramp);
    assert!(close(d[0], 10.0), "{d:?}");
    let d = read("scene.depth", &[("offset", v2([0.25, 0.0]))], &at, &Ramp);
    assert!((d[0] - 12.5).abs() < 1e-3, "{d:?}");
    let fade = read("scene.depth_fade", &[("distance", f(12.0))], &at, &Ramp);
    assert!(close(fade[0], 0.5), "(10 − 4) / 12: {fade:?}");
    let fade = read("scene.depth_fade", &[("distance", f(2.0))], &at, &Ramp);
    assert!(close(fade[0], 1.0), "saturated: {fade:?}");
    let fade = read("scene.depth_fade", &[("distance", f(0.0))], &at, &Ramp);
    assert!(
        fade[0].is_finite(),
        "a zero distance stays finite: {fade:?}"
    );
}

/// Without a scene (shadow passes, the vertex stage, opaque draws) colour is black and the depth
/// the far plane.
#[test]
fn no_scene_is_black_at_the_far_plane() {
    let at = on_screen();
    let c = read("scene.color", &[], &at, &NoScene);
    assert_eq!(&c[..3], &[0.0; 3]);
    let d = read("scene.depth", &[], &at, &NoScene);
    assert!((d[0] - FAR).abs() < 1e-2, "{d:?}");
    let plain = graph(
        &[("r", node("scene.color", &[]))],
        &[("surface.emissive", link("r", "out"))],
    );
    let via_eval = compile(&plain).eval(&at, &|_, _| [1.0; 4]);
    assert_eq!(&via_eval[0].value.c[..3], &[0.0; 3], "eval reads no scene");
}

/// A program says what it reads of the scene: colour, depth (SceneDepth and DepthFade) or
/// nothing (the pixel's place alone).
#[test]
fn programs_report_their_scene_reads() {
    let reads = |op: &str| {
        let drives = [("surface.emissive", link("out", out_pin(op)))];
        compile(&graph(&widened(op, &[]), &drives)).scene_reads()
    };
    assert_eq!(reads("scene.screen_uv"), SceneReads::NONE);
    assert_eq!(reads("scene.pixel_depth"), SceneReads::NONE);
    let color = reads("scene.color");
    assert!(color.color && !color.depth, "{color:?}");
    let fade = reads("scene.depth_fade");
    assert!(!fade.color && fade.depth, "{fade:?}");
    let both = color | fade;
    assert!(both.any());
    assert_eq!(both.names(), vec!["SceneColor", "SceneDepth"]);
    assert!(!SceneReads::NONE.any());
}

/// The vertex stage has no pixel: a World Position Offset reading the scene is refused at the
/// node, naming why.
#[test]
fn the_vertex_stage_refuses_scene_reads() {
    let mut t: BTreeMap<String, u8> = targets();
    t.insert(WORLD_POSITION_OFFSET.to_owned(), 3);
    for op in ["scene.color", "scene.screen_uv", "scene.depth_fade"] {
        let drives = [(WORLD_POSITION_OFFSET, link("out", out_pin(op)))];
        let g = graph(&widened(op, &[]), &drives);
        let e = ShaderProgram::compile(&g, &t).expect_err("refused");
        assert_eq!(e[0].pointer(), "shader.nodes.r", "{op}: {e:?}");
        assert!(e[0].message.contains("pixel"), "{op}: {}", e[0].message);
    }
}
