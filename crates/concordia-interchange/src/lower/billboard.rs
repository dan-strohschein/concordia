//! Sprites and world text (since 1.23; M21 21.19) → `Billboard` and `TextRender`: sizes clamped
//! to what the components accept, the texture by its plain image asset.

use concordia_assets::AssetRef;
use concordia_render_types::{Billboard, Facing, HorizontalAlign, TextRender};

use super::assets::Assets;
use super::ctx::{Ctx, entry};
use super::entity::{Lowered, named};
use crate::model::{IxBillboard, IxFacing, IxSpriteDraw, IxText3d, IxTextAlign};
use crate::report::{ReportCategory, Severity, SourceRef};

const C: ReportCategory = ReportCategory::Component;
/// The largest size or offset the components take, in metres.
const MAX_EXTENT: f64 = 1.0e4;

/// A `Billboard` from `b`.
pub(crate) fn billboard(
    b: &IxBillboard,
    assets: &Assets<'_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Lowered {
    let texture = b.texture.as_ref().and_then(|t| {
        let id = assets.plain(ctx, t.as_str());
        if id.is_none() {
            ctx.report(
                entry(
                    Severity::Approximated,
                    ReportCategory::Texture,
                    at.clone(),
                    "texture",
                    format!("sprite image {t} is not an asset in the document; the quad is plain"),
                )
                .with_fallback("no texture (the tint alone)"),
            );
        }
        id.map(|id| AssetRef::Asset { id, sub: None })
    });
    let draw = &b.draw;
    let mut size = |field: &str, v: f64| ctx.clamp(C, at, field, v, (1.0e-4, MAX_EXTENT));
    let size = [size("size[0]", b.size[0]), size("size[1]", b.size[1])];
    Lowered::Mapped(vec![named(Billboard {
        material: None,
        texture,
        region: b.region,
        size,
        fixed_size: draw.fixed_size,
        pivot: b.pivot,
        offset: offset(draw, at, ctx),
        facing: facing(draw.facing),
        tint: draw.color,
        alpha_mode: super::material::alpha(&at.object, draw.alpha, ctx),
        shaded: draw.shaded,
        double_sided: draw.double_sided,
        depth_test: draw.depth_test,
        cast_shadows: draw.cast_shadows,
        filter: super::assets::texture_filter(b.filter),
    })])
}

/// A `TextRender` from `t`.
pub(crate) fn text(t: &IxText3d, at: &SourceRef, ctx: &mut Ctx<'_>) -> Lowered {
    let draw = &t.draw;
    let text = match t.text.len() > concordia_render_types::billboard::MAX_TEXT_BYTES {
        true => {
            ctx.report(entry(
                Severity::Approximated,
                C,
                at.clone(),
                "text",
                format!(
                    "text of {} bytes is cut to {}",
                    t.text.len(),
                    concordia_render_types::billboard::MAX_TEXT_BYTES
                ),
            ));
            cut(&t.text, concordia_render_types::billboard::MAX_TEXT_BYTES)
        }
        false => t.text.clone(),
    };
    Lowered::Mapped(vec![named(TextRender {
        text,
        size: ctx.clamp(C, at, "size", t.size, (1.0e-4, MAX_EXTENT)),
        resolution: ctx.clamp(C, at, "resolution", f64::from(t.resolution), (1.0, 256.0)),
        color: draw.color,
        align: match t.align {
            IxTextAlign::Left => HorizontalAlign::Left,
            IxTextAlign::Center => HorizontalAlign::Center,
            IxTextAlign::Right => HorizontalAlign::Right,
        },
        facing: facing(draw.facing),
        fixed_size: draw.fixed_size,
        offset: offset(draw, at, ctx),
        alpha_mode: super::material::alpha(&at.object, draw.alpha, ctx),
        shaded: draw.shaded,
        double_sided: draw.double_sided,
        depth_test: draw.depth_test,
        cast_shadows: draw.cast_shadows,
        outline: t.outline.map(|o| concordia_render_types::TextOutline3d {
            width: o
                .width
                .clamp(0.0, f64::from(concordia_render_types::MAX_TEXT_OUTLINE_PX))
                as f32,
            color: o.color.map(|c| c.max(0.0) as f32),
        }),
    })])
}

fn facing(f: IxFacing) -> Facing {
    match f {
        IxFacing::Fixed => Facing::Fixed,
        IxFacing::Camera => Facing::Camera,
        IxFacing::AxisY => Facing::AxisY,
    }
}

/// The draw's offset, clamped.
fn offset(draw: &IxSpriteDraw, at: &SourceRef, ctx: &mut Ctx<'_>) -> [f32; 2] {
    let mut clamp = |field: &str, v: f64| ctx.clamp(C, at, field, v, (-MAX_EXTENT, MAX_EXTENT));
    [
        clamp("offset[0]", draw.offset[0]),
        clamp("offset[1]", draw.offset[1]),
    ]
}

/// `text`'s longest prefix of at most `max` bytes on a character boundary.
fn cut(text: &str, max: usize) -> String {
    let end = (0..=max)
        .rev()
        .find(|&i| text.is_char_boundary(i))
        .unwrap_or(0);
    text[..end].to_owned()
}
