//! Scene reads (M21 21.15, ADR-0441): the pixel's place on the screen and what is already drawn
//! behind it (Unreal's ScreenPosition, PixelPosition, SceneColor, SceneDepth, PixelDepth and
//! DepthFade). Pixel-stage only; SceneColor and SceneDepth are for translucent materials.

use crate::eval::{ShaderIn, screen_uv, v2};
use crate::spec::{Cx, Fallback, OpSpec, PinTy, Res, float, out, pin, reads};
use crate::value::Value;

/// The scene-read family (M21 21.15): pixel-only, translucent surfaces only.
pub(crate) const FAMILY: &str = "scene";

fn scene(
    op: &'static str,
    docs: &'static str,
    inputs: Vec<crate::spec::InSpec>,
    width: u8,
    eval: crate::spec::EvalFn,
    slang: &'static str,
) -> OpSpec {
    OpSpec {
        op,
        family: FAMILY,
        docs,
        inputs,
        result: Res::Fixed(width),
        outputs: out(),
        eval,
        slang,
    }
}

/// The screen point a scene read samples: `uv` moved by `offset`.
fn point(a: &[Value]) -> [f32; 2] {
    [a[0].at(0) + a[1].at(0), a[0].at(1) + a[1].at(1)]
}

/// The linear view depth (metres ahead of the camera) of device depth `z`, through the inverse
/// projection, as `sg_linear_depth` (0 where the projection is degenerate).
pub(crate) fn linear_depth(i: &ShaderIn, z: f32) -> f32 {
    let m = &i.inv_projection;
    let (vz, vw) = (m[2][2] * z + m[3][2], m[2][3] * z + m[3][3]);
    -super::sdiv(vz, vw)
}

/// The surface's own linear view depth, as `sg_pixel_depth`.
pub(crate) fn pixel_depth(i: &ShaderIn) -> f32 {
    let (m, p) = (&i.view_matrix, i.world);
    -(m[0][2] * p[0] + m[1][2] * p[1] + m[2][2] * p[2] + m[3][2])
}

/// Where scene reads sample, `uv` (the pixel's own point) moved by `offset` (refraction).
fn sampled_at() -> Vec<crate::spec::InSpec> {
    vec![
        reads("uv", PinTy::Vec2, Fallback::ScreenUv),
        pin("offset", PinTy::Vec2, [0.0; 4]),
    ]
}

fn scene_depth(c: &Cx, at: [f32; 2]) -> f32 {
    linear_depth(c.input, c.scene.depth(at))
}

pub(super) fn ops() -> Vec<OpSpec> {
    vec![
        scene(
            "scene.screen_uv",
            "The pixel's place on the screen, 0..1 from the top left (Unreal's ScreenPosition).",
            Vec::new(),
            2,
            |c, _| v2(screen_uv(c.input)),
            "sg_screen_uv(cx.i)",
        ),
        scene(
            "scene.pixel_position",
            "The pixel's position in pixels from the top left, centres at .5 (PixelPosition).",
            Vec::new(),
            2,
            |c, _| v2(c.input.pixel),
            "cx.i.pixel",
        ),
        scene(
            "scene.color",
            "The lit opaque scene behind the pixel at `uv` moved by `offset`, linear and exposed \
             (Unreal's SceneColor; translucent materials only).",
            sampled_at(),
            3,
            |c, a| {
                let [r, g, b] = c.scene.color(point(a));
                Value::of([r, g, b, 0.0], 3)
            },
            "cx.d.scene_color({uv} + {offset})",
        ),
        scene(
            "scene.depth",
            "How far ahead of the camera the opaque scene is at `uv` moved by `offset`, in metres \
             (Unreal's SceneDepth; the far plane where nothing is; translucent materials only).",
            sampled_at(),
            1,
            |c, a| Value::scalar(scene_depth(c, point(a))),
            "sg_linear_depth(cx.i, cx.d.scene_depth({uv} + {offset}))",
        ),
        scene(
            "scene.pixel_depth",
            "How far ahead of the camera the surface itself is, in metres (Unreal's PixelDepth).",
            Vec::new(),
            1,
            |c, _| Value::scalar(pixel_depth(c.input)),
            "sg_pixel_depth(cx.i)",
        ),
        scene(
            "scene.depth_fade",
            "0 where the surface meets the opaque scene behind it, rising to 1 `distance` metres \
             in front of it (Unreal's DepthFade; translucent materials only).",
            vec![float("distance", 1.0)],
            1,
            |c, a| {
                let gap = scene_depth(c, screen_uv(c.input)) - pixel_depth(c.input);
                Value::scalar(super::sat(super::sdiv(gap, a[0].x())))
            },
            "saturate(sg_sdiv(sg_linear_depth(cx.i, cx.d.scene_depth(sg_screen_uv(cx.i))) - \
             sg_pixel_depth(cx.i), {distance}))",
        ),
    ]
}

/// The scene reads a step's op makes: (colour, depth).
pub(crate) fn reads_of(op: &str) -> (bool, bool) {
    match op {
        "scene.color" => (true, false),
        "scene.depth" | "scene.depth_fade" => (false, true),
        _ => (false, false),
    }
}
