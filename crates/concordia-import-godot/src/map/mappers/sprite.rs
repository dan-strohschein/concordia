//! `Sprite3D` → a billboard and `Label3D` → 3D text (M21 21.19), with `SpriteBase3D`'s and
//! `GeometryInstance3D`'s drawing state. Godot's defaults are from its class reference (4.x):
//! `pixel_size` 0.01 (sprites) and 0.005 (labels), `centered`, `modulate` white, billboard off,
//! `transparent`, unshaded, double-sided, depth-tested, `font_size` 32, centred text.

use concordia_interchange::{
    IxAlphaMode, IxAssetKind, IxBillboard, IxComponent, IxFacing, IxId, IxSpriteDraw, IxText3d,
    IxTextAlign, IxTextOutline, ReportCategory, Severity,
};

use super::{boolean, float, int};
use crate::map::registry::NodeMapper;
use crate::map::value::{file_asset, file_id, srgb_to_linear};
use crate::map::view::{MappedNode, NodeView, Resolved};
use crate::text::GodotVariant;

const C: ReportCategory = ReportCategory::Component;
/// `SpriteBase3D.billboard`: `BILLBOARD_ENABLED` and `BILLBOARD_FIXED_Y`.
const BILLBOARD_ENABLED: i64 = 1;
const BILLBOARD_FIXED_Y: i64 = 2;
/// `SpriteBase3D.alpha_cut`: `ALPHA_CUT_DISCARD`, `ALPHA_CUT_OPAQUE_PREPASS`, `ALPHA_CUT_HASH`.
const ALPHA_CUT_DISCARD: i64 = 1;
const ALPHA_CUT_OPAQUE_PREPASS: i64 = 2;
const ALPHA_CUT_HASH: i64 = 3;
/// `SpriteBase3D.axis`: Z, the default.
const AXIS_Z: i64 = 2;
/// `SpriteBase3D.texture_filter`: `TEXTURE_FILTER_LINEAR_WITH_MIPMAPS`, the default.
const FILTER_LINEAR_MIPMAPS: i64 = 3;
/// `GeometryInstance3D.cast_shadow`: `SHADOW_CASTING_SETTING_OFF`.
const SHADOW_OFF: i64 = 0;
/// `HorizontalAlignment` and `VerticalAlignment`: left/top, centre, right/bottom, fill.
const ALIGN_LEFT: i64 = 0;
const ALIGN_CENTER: i64 = 1;
const ALIGN_RIGHT: i64 = 2;

/// Maps `Sprite3D`.
pub(crate) struct Sprite;

impl NodeMapper for Sprite {
    fn name(&self) -> &'static str {
        "sprite3d"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let pixel_size = float(node, out, C, "pixel_size", 0.01);
        // Reported even without an image: a script may set one.
        texture_filter(node, out);
        let Some((texture, image)) = texture(node, out) else {
            out.note(
                Severity::Info,
                C,
                "texture",
                "sprite_texture",
                "a sprite without an image file draws nothing (as in Godot); no billboard",
            );
            return;
        };
        let (region, pixels) = frame(node, out, image);
        let pivot = match boolean(node, out, C, "centered", true) {
            true => [0.5, 0.5],
            false => [0.0, 0.0],
        };
        let mut draw = draw_state(node, out, pixel_size, 1);
        draw.alpha = sprite_alpha(node, out);
        unmapped_sprite_state(node, out);
        out.components.push(IxComponent::Billboard(IxBillboard {
            texture: Some(texture),
            region: (!texture_region_is_whole(region)).then_some(region),
            size: [pixels[0] * pixel_size, pixels[1] * pixel_size],
            pivot,
            draw,
        }));
    }
}

/// Maps `Label3D`.
pub(crate) struct Label;

impl NodeMapper for Label {
    fn name(&self) -> &'static str {
        "label3d"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let pixel_size = float(node, out, C, "pixel_size", 0.005);
        let font_size = float(node, out, C, "font_size", 32.0).max(1.0);
        let text = match node.get("text") {
            Some(GodotVariant::String(s)) => s.clone(),
            None => String::new(),
            Some(_) => {
                out.reject(C, "text", "text should be a string; the label is empty");
                String::new()
            }
        };
        let text = match boolean(node, out, C, "uppercase", false) {
            true => text.to_uppercase(),
            false => text,
        };
        let mut draw = draw_state(node, out, pixel_size, SHADOW_OFF);
        draw.alpha = sprite_alpha(node, out);
        label_notes(node, out);
        if font_size > 256.0 {
            out.note(
                Severity::Approximated,
                C,
                "font_size",
                "font_size",
                format!("glyphs are rasterized at most 256 px per em; {font_size} is drawn at 256"),
            );
        }
        let align = align(node, out);
        let outline = label_outline(node, out);
        out.components.push(IxComponent::Text3d(IxText3d {
            text,
            size: font_size * pixel_size,
            resolution: font_size.min(256.0) as f32,
            align,
            draw,
            outline,
        }));
    }
}

/// The drawing state both share: facing, sizing, colour and surface flags (`cast_shadow`'s
/// default differs: Label3D's is off).
fn draw_state(
    node: &NodeView<'_>,
    out: &mut MappedNode,
    pixel_size: f64,
    shadow_default: i64,
) -> IxSpriteDraw {
    let offset = match node.get("offset") {
        Some(GodotVariant::Vector2([x, y])) if x.is_finite() && y.is_finite() => [*x, *y],
        None => [0.0, 0.0],
        Some(_) => {
            out.reject(
                C,
                "offset",
                "offset should be a finite Vector2; none is used",
            );
            [0.0, 0.0]
        }
    };
    IxSpriteDraw {
        facing: match int(node, out, C, "billboard", 0) {
            BILLBOARD_ENABLED => IxFacing::Camera,
            BILLBOARD_FIXED_Y => IxFacing::AxisY,
            _ => IxFacing::Fixed,
        },
        fixed_size: boolean(node, out, C, "fixed_size", false),
        offset: offset.map(|v| v * pixel_size),
        color: modulate(node, out),
        alpha: IxAlphaMode::Blend,
        shaded: boolean(node, out, C, "shaded", false),
        double_sided: boolean(node, out, C, "double_sided", true),
        depth_test: !boolean(node, out, C, "no_depth_test", false),
        cast_shadows: int(node, out, C, "cast_shadow", shadow_default) != SHADOW_OFF,
    }
}

/// `modulate` (nonlinear sRGB, straight alpha) as linear RGBA.
fn modulate(node: &NodeView<'_>, out: &mut MappedNode) -> [f32; 4] {
    color(node, out, "modulate", [1.0; 4])
}

/// Colour property `key` (nonlinear sRGB, straight alpha) as linear RGBA; `default` (linear)
/// when unset or bad.
fn color(node: &NodeView<'_>, out: &mut MappedNode, key: &str, default: [f32; 4]) -> [f32; 4] {
    match node.get(key) {
        None => default,
        Some(GodotVariant::Color([r, g, b, a])) if [r, g, b, a].iter().all(|c| c.is_finite()) => {
            let [r, g, b] = [*r, *g, *b].map(|c| srgb_to_linear(c) as f32);
            [r, g, b, *a as f32]
        }
        Some(_) => {
            out.reject(
                C,
                key,
                format!("{key} should be a finite Color; the default is used"),
            );
            default
        }
    }
}

/// Label3D's outline (M21 21.40): `outline_size` is the stroke's full width in font pixels,
/// centred on the glyph's edge, so it reaches half of it out; `outline_modulate` its colour.
fn label_outline(node: &NodeView<'_>, out: &mut MappedNode) -> Option<IxTextOutline> {
    let size = float(node, out, C, "outline_size", 12.0);
    if size <= 0.0 {
        return None;
    }
    let [r, g, b, a] = color(node, out, "outline_modulate", [0.0, 0.0, 0.0, 1.0]);
    Some(IxTextOutline {
        width: size / 2.0,
        color: [r, g, b, a].map(f64::from),
    })
}

/// The blending `transparent`, `alpha_cut` and `alpha_scissor_threshold` give.
fn sprite_alpha(node: &NodeView<'_>, out: &mut MappedNode) -> IxAlphaMode {
    let threshold = float(node, out, C, "alpha_scissor_threshold", 0.5) as f32;
    let cut = int(node, out, C, "alpha_cut", 0);
    if !boolean(node, out, C, "transparent", true) && cut == 0 {
        return IxAlphaMode::Opaque;
    }
    match cut {
        ALPHA_CUT_DISCARD => IxAlphaMode::Mask { cutoff: threshold },
        ALPHA_CUT_OPAQUE_PREPASS => {
            out.note(
                Severity::Approximated,
                C,
                "alpha_cut",
                "alpha_cut",
                "ALPHA_CUT_OPAQUE_PREPASS is drawn blended (no depth prepass for blended sprites)",
            );
            IxAlphaMode::Blend
        }
        ALPHA_CUT_HASH => {
            out.note(
                Severity::Approximated,
                C,
                "alpha_cut",
                "alpha_cut",
                format!("ALPHA_CUT_HASH is cut at {threshold} (no hashed alpha)"),
            );
            IxAlphaMode::Mask { cutoff: threshold }
        }
        _ => IxAlphaMode::Blend,
    }
}

/// The image `texture` names and its size in pixels; `None` (reported) for an embedded texture
/// or one whose size can't be read.
pub(crate) fn texture(node: &NodeView<'_>, out: &mut MappedNode) -> Option<(IxId, [f64; 2])> {
    let path = match node.resource("texture")? {
        Resolved::External { path, .. } => path,
        Resolved::Internal { resource, .. } => {
            out.reject(
                ReportCategory::Texture,
                "texture",
                format!(
                    "{} (an embedded texture) has no engine image; the quad is plain",
                    resource.type_name
                ),
            );
            return None;
        }
    };
    let file = node.ctx.root.join(path.relative());
    let (w, h) = match image::image_dimensions(&file) {
        Ok(size) => size,
        Err(e) => {
            out.reject(
                ReportCategory::Texture,
                "texture",
                format!("{path}: its size can't be read ({e}); the quad is plain"),
            );
            return None;
        }
    };
    out.assets.push(file_asset(&path, IxAssetKind::Image));
    Some((file_id(&path), [f64::from(w), f64::from(h)]))
}

/// The shown part of an `image`-pixel texture as a UV region, and its size in pixels:
/// `region_rect` (when `region_enabled`), then the `frame` of `hframes` × `vframes`.
pub(crate) fn frame(
    node: &NodeView<'_>,
    out: &mut MappedNode,
    image: [f64; 2],
) -> ([f32; 4], [f64; 2]) {
    let mut rect = [0.0, 0.0, image[0], image[1]];
    if boolean(node, out, C, "region_enabled", false) {
        match node.get("region_rect") {
            Some(GodotVariant::Rect2(r))
                if r.iter().all(|v| v.is_finite()) && r[2] > 0.0 && r[3] > 0.0 =>
            {
                rect = *r;
            }
            _ => out.reject(
                C,
                "region_rect",
                "region_rect should be a Rect2 with a positive size; the whole texture is shown",
            ),
        }
    }
    let hframes = int(node, out, C, "hframes", 1).max(1);
    let vframes = int(node, out, C, "vframes", 1).max(1);
    let index = int(node, out, C, "frame", 0).clamp(0, hframes * vframes - 1);
    let (w, h) = (rect[2] / hframes as f64, rect[3] / vframes as f64);
    let x = rect[0] + (index % hframes) as f64 * w;
    let y = rect[1] + (index / hframes) as f64 * h;
    let uv =
        [x / image[0], y / image[1], w / image[0], h / image[1]].map(|v| v.clamp(0.0, 1.0) as f32);
    (uv, [w, h])
}

/// Whether `region` is the whole texture.
fn texture_region_is_whole(region: [f32; 4]) -> bool {
    region == [0.0, 0.0, 1.0, 1.0]
}

/// The line alignment; vertical alignment other than centre and fill are reported.
fn align(node: &NodeView<'_>, out: &mut MappedNode) -> IxTextAlign {
    if int(node, out, C, "vertical_alignment", ALIGN_CENTER) != ALIGN_CENTER {
        out.note(
            Severity::Approximated,
            C,
            "vertical_alignment",
            "vertical_alignment",
            "3D text is centred vertically on its origin",
        );
    }
    match int(node, out, C, "horizontal_alignment", ALIGN_CENTER) {
        ALIGN_LEFT => IxTextAlign::Left,
        ALIGN_CENTER => IxTextAlign::Center,
        ALIGN_RIGHT => IxTextAlign::Right,
        _ => {
            out.note(
                Severity::Approximated,
                C,
                "horizontal_alignment",
                "horizontal_alignment",
                "HORIZONTAL_ALIGNMENT_FILL lines start at the origin",
            );
            IxTextAlign::Left
        }
    }
}

/// Sprite state the billboard can't express, reported.
fn unmapped_sprite_state(node: &NodeView<'_>, out: &mut MappedNode) {
    if int(node, out, C, "axis", AXIS_Z) != AXIS_Z {
        out.note(
            Severity::Approximated,
            C,
            "axis",
            "axis",
            "a sprite facing X or Y is drawn facing the node's Z (turn the node instead)",
        );
    }
    for flip in ["flip_h", "flip_v"] {
        if boolean(node, out, C, flip, false) {
            out.note(
                Severity::Dropped,
                C,
                flip,
                flip,
                format!("{flip} has no billboard equivalent; the image is not flipped"),
            );
        }
    }
}

/// `texture_filter` (M21 21.76): billboards sample their image with the engine's one filter,
/// trilinear (linear with mipmaps, Godot's default); another filter is reported. Neither the
/// billboard nor the texture has a filter setting (Unreal's is the texture's Filter).
fn texture_filter(node: &NodeView<'_>, out: &mut MappedNode) {
    let (severity, message) = match int(node, out, C, "texture_filter", FILTER_LINEAR_MIPMAPS) {
        FILTER_LINEAR_MIPMAPS => return,
        // Nearest, with or without mipmaps (and anisotropic).
        f @ (0 | 2 | 4) => (
            Severity::Approximated,
            format!(
                "texture_filter {f} (nearest) samples the image filtered (linear with mipmaps), \
                 so pixel art draws slightly blurred: the engine has no per-sprite or \
                 per-texture filter setting"
            ),
        ),
        f => (
            Severity::Info,
            format!(
                "texture_filter {f} samples the image linear with mipmaps, the engine's one \
                 billboard filter"
            ),
        ),
    };
    out.note(severity, C, "texture_filter", "texture_filter", message);
}

/// Label state 3D text can't express, reported.
fn label_notes(node: &NodeView<'_>, out: &mut MappedNode) {
    if int(node, out, C, "outline_render_priority", -1) != -1 {
        out.note(
            Severity::Approximated,
            C,
            "outline_render_priority",
            "outline",
            "the outline always draws just behind its text",
        );
    }
    if node
        .get("font")
        .is_some_and(|f| !matches!(f, GodotVariant::Nil))
    {
        out.note(
            Severity::Approximated,
            C,
            "font",
            "font",
            "3D text uses the built-in Noto Sans",
        );
    }
    if int(node, out, C, "autowrap_mode", 0) != 0 {
        out.note(
            Severity::Approximated,
            C,
            "autowrap_mode",
            "autowrap",
            "3D text breaks lines only at newlines",
        );
    }
}
