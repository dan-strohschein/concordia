//! Drawing a `UiCanvas` (M21 21.31): each element mapped from the widget's local space (through
//! the current transform) to target pixels, then as quads where it stays axis-aligned (rects,
//! images, glyphs) and as custom-vertex triangles otherwise (strokes, arcs, circles, polygons).

use std::f32::consts::TAU;

use concordia_api::UiPaint;
use concordia_assets::AssetRef;
use concordia_core::math::Vec2;

use super::{Base, Drawer, GlyphPass, Px, half_texel_inset, region};
use crate::canvas::{
    Affine, DrawElement, Tri, UiCanvas, arc_points, band, circle_segments, fill_polygon,
    hairline_width, stroke,
};
use crate::layout::NodeLayout;
use crate::text::TextBlock;

/// One element's mapping to pixels.
struct Map(Affine);

impl Map {
    fn point(&self, p: [f32; 2]) -> [f32; 2] {
        self.0.transform_point2(Vec2::from(p)).into()
    }

    fn points(&self, ps: &[[f32; 2]]) -> Vec<[f32; 2]> {
        ps.iter().map(|p| self.point(*p)).collect()
    }

    /// Pixels per local unit (the geometric mean of the axes).
    fn scale(&self) -> f32 {
        self.0.matrix2.determinant().abs().sqrt()
    }

    /// Whether rects stay upright rects (no rotation, skew or flip).
    fn upright(&self) -> bool {
        let m = self.0.matrix2;
        m.x_axis.y == 0.0 && m.y_axis.x == 0.0 && m.x_axis.x > 0.0 && m.y_axis.y > 0.0
    }
}

/// The bounds `[x, y, w, h]` of `points`.
fn bounds(points: &[[f32; 2]]) -> [f32; 4] {
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in points {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    [lo[0], lo[1], hi[0] - lo[0], hi[1] - lo[1]]
}

fn corners([x, y, w, h]: [f32; 4]) -> Vec<[f32; 2]> {
    vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]]
}

fn clear(c: [f32; 4]) -> [f32; 4] {
    [c[0], c[1], c[2], 0.0]
}

impl Drawer<'_> {
    /// A canvas's elements in order, over its node's own widgets.
    pub(super) fn canvas(
        &mut self,
        canvas: &UiCanvas,
        node: &NodeLayout,
        texts: Option<&Vec<TextBlock>>,
        base: &Base,
        px: &Px,
    ) {
        let base = match canvas.clip {
            true => base.within(px.clip(node.rect)),
            false => *base,
        };
        let [ox, oy] = px.point([node.rect.x, node.rect.y]);
        let [sx, sy] = [px.map.scale[0] * px.scale, px.map.scale[1] * px.scale];
        let to_px = Affine::from_cols_array(&[sx, 0.0, 0.0, sy, ox, oy]);
        let mut map = Map(to_px);
        let mut blocks = texts.into_iter().flatten();
        for element in &canvas.elements {
            match element {
                DrawElement::Transform(cols) => {
                    map = Map(to_px * Affine::from_cols_array(cols));
                }
                DrawElement::Text {
                    position, outline, ..
                } => {
                    if let Some(block) = blocks.next() {
                        self.canvas_text(block, *position, *outline, &map, &base);
                    }
                }
                other => self.element(other, &map, &base),
            }
        }
    }

    fn element(&mut self, element: &DrawElement, map: &Map, base: &Base) {
        match element {
            DrawElement::Line {
                from,
                to,
                color,
                width,
                antialiased,
            } => {
                let w = hairline_width(*width, map.scale());
                let tris = stroke(&map.points(&[*from, *to]), &[*color], w, *antialiased);
                self.triangles(tris, None, base);
            }
            DrawElement::Polyline {
                points,
                colors,
                width,
                antialiased,
            } => {
                let w = hairline_width(*width, map.scale());
                self.triangles(
                    stroke(&map.points(points), colors, w, *antialiased),
                    None,
                    base,
                );
            }
            DrawElement::Arc {
                center,
                radius,
                start,
                end,
                points,
                color,
                width,
                antialiased,
            } => {
                let pts = map.points(&arc_points(*center, *radius, *start, *end, *points));
                let w = hairline_width(*width, map.scale());
                self.triangles(stroke(&pts, &[*color], w, *antialiased), None, base);
            }
            DrawElement::Circle {
                center,
                radius,
                color,
                filled,
                width,
                antialiased,
            } => self.circle(
                *center,
                *radius,
                *color,
                (*filled, *width, *antialiased),
                map,
                base,
            ),
            DrawElement::Rect {
                rect,
                color,
                filled,
                width,
            } => self.canvas_rect(*rect, *color, *filled, *width, map, base),
            DrawElement::Polygon {
                points,
                colors,
                uvs,
                texture,
            } => {
                let index = match texture {
                    Some(t) => match self.texture(t) {
                        Some((i, _)) => Some(i),
                        None => return,
                    },
                    None => None,
                };
                self.triangles(fill_polygon(&map.points(points), colors, uvs), index, base);
            }
            DrawElement::Texture {
                texture,
                position,
                size,
                region: r,
                tint,
            } => self.canvas_texture(texture, *position, *size, *r, *tint, map, base),
            DrawElement::Text { .. } | DrawElement::Transform(_) => {}
        }
    }

    fn triangles(&mut self, tris: Vec<Tri>, texture: Option<u32>, base: &Base) {
        for t in tris {
            let paint = UiPaint::Triangle {
                points: t.points,
                colors: t.colors,
                uvs: t.uvs,
                texture,
            };
            self.push(bounds(&t.points), paint, base);
        }
    }

    /// A filled circle (with a one-pixel feather when antialiased) or its outline.
    fn circle(
        &mut self,
        center: [f32; 2],
        radius: f32,
        color: [f32; 4],
        (filled, width, antialiased): (bool, f32, bool),
        map: &Map,
        base: &Base,
    ) {
        let scale = map.scale();
        let n = circle_segments(radius * scale);
        let ring = |r: f32| {
            let mut pts = arc_points(center, r.max(0.0), 0.0, TAU, n + 1);
            pts.pop();
            map.points(&pts)
        };
        if !filled {
            let mut pts = ring(radius);
            pts.push(pts[0]);
            let w = hairline_width(width, scale);
            self.triangles(stroke(&pts, &[color], w, antialiased), None, base);
            return;
        }
        if !antialiased {
            self.triangles(fill_polygon(&ring(radius), &[color], &[]), None, base);
            return;
        }
        let half = 0.5 / scale.max(f32::MIN_POSITIVE);
        let inner = ring(radius - half);
        self.triangles(fill_polygon(&inner, &[color], &[]), None, base);
        let feather = band(&inner, &ring(radius + half), color, clear(color));
        self.triangles(feather, None, base);
    }

    /// A rect as a quad while upright (filled, or a border centred on its edges), else as a
    /// polygon or a closed outline.
    fn canvas_rect(
        &mut self,
        rect: [f32; 4],
        color: [f32; 4],
        filled: bool,
        width: f32,
        map: &Map,
        base: &Base,
    ) {
        let pts = map.points(&corners(rect));
        let w = hairline_width(width, map.scale());
        match (map.upright(), filled) {
            (true, true) => {
                self.push(bounds(&pts), UiPaint::Solid(color), base);
            }
            (true, false) => {
                let [x, y, bw, bh] = bounds(&pts);
                let quad = self.push(
                    [x - w / 2.0, y - w / 2.0, bw + w, bh + w],
                    UiPaint::None,
                    base,
                );
                quad.border = w;
                quad.border_color = color;
            }
            (false, true) => self.triangles(fill_polygon(&pts, &[color], &[]), None, base),
            (false, false) => {
                let mut closed = pts;
                closed.push(closed[0]);
                self.triangles(stroke(&closed, &[color], w, false), None, base);
            }
        }
    }

    /// An image (or its region) at `position`, a quad while upright, else two triangles.
    #[allow(clippy::too_many_arguments)]
    fn canvas_texture(
        &mut self,
        texture: &AssetRef,
        position: [f32; 2],
        size: Option<[f32; 2]>,
        r: Option<[u32; 4]>,
        tint: [f32; 4],
        map: &Map,
        base: &Base,
    ) {
        let Some((index, data)) = self.texture(texture) else {
            return;
        };
        let Some((pixels, mut uv)) = region(&data, r) else {
            return;
        };
        if r.is_some() {
            uv = half_texel_inset(uv, data.size());
        }
        let [w, h] = size.unwrap_or(pixels);
        let pts = map.points(&corners([position[0], position[1], w, h]));
        if map.upright() {
            let paint = UiPaint::Texture {
                texture: index,
                uv,
                tint,
            };
            self.push(bounds(&pts), paint, base);
            return;
        }
        let uvs = [
            [uv[0], uv[1]],
            [uv[2], uv[1]],
            [uv[2], uv[3]],
            [uv[0], uv[3]],
        ];
        self.triangles(fill_polygon(&pts, &[tint], &uvs), Some(index), base);
    }

    /// A text element's glyphs, its first baseline's left end at `position` (upright glyphs);
    /// with an `outline` above zero, only their outline (M21 21.40).
    fn canvas_text(
        &mut self,
        block: &TextBlock,
        position: [f32; 2],
        outline: f32,
        map: &Map,
        base: &Base,
    ) {
        let baseline = block.lines.first().map_or(0.0, |l| l.baseline);
        let origin = [position[0], position[1] - baseline];
        let place = |p: [f32; 2]| map.point([origin[0] + p[0], origin[1] + p[1]]);
        match outline > 0.0 {
            true => {
                let layer = GlyphPass {
                    offset: [0.0; 2],
                    outline: outline * map.scale(),
                    color: None,
                };
                self.glyph_pass(block, &place, map.scale(), base, &layer);
            }
            false => self.placed_glyphs(block, &place, map.scale(), base, None),
        }
    }
}
