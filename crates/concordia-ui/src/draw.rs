//! The draw list: every laid-out node's background, border, nine-patch, image, progress,
//! separator and glyphs, mapped from UI space to target pixels (the root's canvas map, then the
//! frame's scale), back to front.

use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_api::{UiDrawList, UiFrame, UiMask, UiPaint, UiQuad, UiTexture, UiTextureFormat};
use concordia_assets::AssetRef;
use concordia_core::id::EntityId;
use concordia_core::math::{Affine2, Vec2};

use crate::assets::{ImageData, UiAssets};
use crate::atlas::GlyphAtlas;
use crate::geom::Rect;
use crate::layout::{NodeLayout, UNBOUNDED, UiLayout};
use crate::paint::{
    background_paint, image_quads, nine_patch_quads, progress_fill, separator_rect,
};
use crate::root::CanvasMap;
use crate::scene::{UiElement, UiScene};
use crate::style::{Background, ResolvedStyle};
use crate::text::{PlacedGlyph, TextBlock};
use crate::text_fx::{GlyphAt, GlyphFx, glyph_fx};
use crate::widgets::{Overflow, UiImage, UiNinePatch, UiProgress, UiText, VAlign};

mod canvas;
mod controls;

pub use controls::{FOCUS_COLOR, KNOB_DARK, LIST_BG, TIP_BG};

/// The `ui_bounds` outline color (linear RGBA).
pub const BOUNDS_COLOR: [f32; 4] = [0.1, 0.9, 1.0, 1.0];
/// Atlas pages' texture keys have this bit set; images' never do.
const ATLAS_KEY: u64 = 1 << 63;

/// Builds the draw list for `layout` (computed for `frame.logical()`).
pub fn draw_list(
    scene: &UiScene,
    layout: &UiLayout,
    atlas: &mut GlyphAtlas,
    assets: &mut dyn UiAssets,
    frame: &UiFrame,
) -> UiDrawList {
    let mut elements = BTreeMap::new();
    for tree in &scene.trees {
        index(&tree.element, &mut elements);
    }
    let mut d = Drawer {
        list: UiDrawList::default(),
        images: BTreeMap::new(),
        pages: BTreeMap::new(),
        atlas,
        assets,
        time: scene.time,
        viewport: [frame.width as f32, frame.height as f32],
        gpu_materials: frame.gpu_materials,
    };
    for root in &layout.roots {
        let px = Px {
            map: root.map,
            scale: frame.scale,
        };
        for id in layout
            .order
            .iter()
            .filter(|id| layout.nodes[*id].root == root.entity)
        {
            if let Some(el) = elements.get(id) {
                let start = d.list.quads.len();
                d.node(el, &layout.nodes[id], layout.texts.get(id), &px);
                let base = Base {
                    clip: px.clip(layout.nodes[id].clip),
                    opacity: layout.nodes[id].opacity,
                };
                if let Some(canvas) = &el.canvas {
                    let texts = layout.canvas_texts.get(id);
                    d.canvas(canvas, &layout.nodes[id], texts, &base, &px);
                }
                d.controls(el, &layout.nodes[id], layout.parts.get(id), &base, &px);
                let blend = el.node.blend;
                d.list.quads[start..].iter_mut().for_each(|q| {
                    look_through(q, &layout.nodes[id], &base, &px);
                    q.blend = blend;
                });
            }
        }
        d.bars(layout, &elements, root.entity, &px);
    }
    d.top(layout, frame.scale);
    d.list.space = blend_space(scene);
    if frame.bounds {
        d.bounds(layout, frame.scale);
    }
    d.finish()
}

/// The frame's blend space: sRGB-encoded when any root asks for it (M21 21.96).
fn blend_space(scene: &UiScene) -> concordia_api::UiBlendSpace {
    use concordia_api::UiBlendSpace;
    match scene
        .trees
        .iter()
        .any(|t| t.root.blend_space == UiBlendSpace::Srgb)
    {
        true => UiBlendSpace::Srgb,
        false => UiBlendSpace::Linear,
    }
}

fn index<'e>(el: &'e UiElement, out: &mut BTreeMap<EntityId, &'e UiElement>) {
    out.insert(el.entity, el);
    for child in &el.children {
        index(child, out);
    }
}

/// UI space → target pixels.
#[derive(Debug, Clone, Copy)]
struct Px {
    map: CanvasMap,
    scale: f32,
}

impl Px {
    fn point(&self, p: [f32; 2]) -> [f32; 2] {
        let v = self.map.apply(p);
        [v[0] * self.scale, v[1] * self.scale]
    }

    fn rect(&self, r: Rect) -> [f32; 4] {
        let [x, y] = self.point([r.x, r.y]);
        [
            x,
            y,
            r.w * self.map.scale[0] * self.scale,
            r.h * self.map.scale[1] * self.scale,
        ]
    }

    fn len(&self, v: f32) -> f32 {
        v * self.map.scale[0].min(self.map.scale[1]) * self.scale
    }

    fn clip(&self, r: Rect) -> [f32; 4] {
        if r == UNBOUNDED {
            return unbounded();
        }
        let [x, y, w, h] = self.rect(r);
        [x, y, x + w, y + h]
    }
}

impl Px {
    /// UI-space affine `a` as a map of target pixels.
    fn affine(&self, a: Affine2) -> Affine2 {
        let to_px = Affine2::from_scale_angle_translation(
            Vec2::from(self.map.scale) * self.scale,
            0.0,
            Vec2::from(self.map.offset) * self.scale,
        );
        to_px * a * to_px.inverse()
    }
}

/// Puts a node's quad through its colour multiply and render transform (M21 21.49): its own
/// boxes through the node's transform, clips set above it through theirs (a turned clip is
/// clipped to its bounding box).
fn look_through(q: &mut UiQuad, node: &NodeLayout, base: &Base, px: &Px) {
    if node.tint != [1.0; 4] {
        tint(q, node.tint);
    }
    let own = px.affine(node.transform);
    if own != Affine2::IDENTITY {
        q.transform = own.to_cols_array();
    }
    if q.clip == unbounded() {
        return;
    }
    let by = match q.clip == base.clip {
        true => px.affine(node.clip_transform),
        false => own,
    };
    if by != Affine2::IDENTITY {
        q.clip = bounds_of(by, q.clip);
    }
}

/// The bounding box of `clip` (`[x0, y0, x1, y1]`) mapped by `a`.
fn bounds_of(a: Affine2, [x0, y0, x1, y1]: [f32; 4]) -> [f32; 4] {
    let corners =
        [[x0, y0], [x1, y0], [x0, y1], [x1, y1]].map(|c| a.transform_point2(Vec2::from(c)));
    let lo = corners.iter().fold(Vec2::splat(f32::MAX), |m, c| m.min(*c));
    let hi = corners.iter().fold(Vec2::splat(f32::MIN), |m, c| m.max(*c));
    [lo.x, lo.y, hi.x, hi.y]
}

/// Multiplies every colour `q` draws by `by` (linear RGBA).
fn tint(q: &mut UiQuad, by: [f32; 4]) {
    let mul = |c: &mut [f32; 4]| {
        for (c, b) in c.iter_mut().zip(by) {
            *c *= b;
        }
    };
    mul(&mut q.border_color);
    match &mut q.paint {
        UiPaint::None => {}
        UiPaint::Solid(c) => mul(c),
        UiPaint::Linear { stops, .. } | UiPaint::Radial { stops, .. } => {
            stops.iter_mut().for_each(|s| mul(&mut s.color));
        }
        UiPaint::Texture { tint, .. } => mul(tint),
        UiPaint::Glyph { color, .. } => mul(color),
        UiPaint::Triangle { colors, .. } => colors.iter_mut().for_each(mul),
    }
}

fn unbounded() -> [f32; 4] {
    UiQuad::new([0.0; 4], UiPaint::None).clip
}

fn as_rect([x, y, w, h]: [f32; 4]) -> Rect {
    Rect::new(x, y, w, h)
}

/// One layer of a text block's glyphs, in pixels: the shadow, the outline or the fill.
struct GlyphPass {
    /// Shift from the glyphs' pens.
    offset: [f32; 2],
    /// Dilation of each mask.
    outline: f32,
    /// One colour for every glyph (none: each run's).
    color: Option<[f32; 4]>,
}

struct Drawer<'a> {
    list: UiDrawList,
    images: BTreeMap<String, Option<(u32, Arc<ImageData>)>>,
    pages: BTreeMap<u32, u32>,
    atlas: &'a mut GlyphAtlas,
    assets: &'a mut dyn UiAssets,
    /// Simulated seconds, for UI materials and text effects.
    time: f32,
    /// The target's size in pixels, for UI materials.
    viewport: [f32; 2],
    /// Material-filled boxes are drawn by the renderer (M21 21.61), not baked.
    gpu_materials: bool,
}

impl Drawer<'_> {
    fn node(&mut self, el: &UiElement, node: &NodeLayout, text: Option<&TextBlock>, px: &Px) {
        let base = Base {
            clip: px.clip(node.clip),
            opacity: node.opacity,
        };
        let rect = px.rect(node.rect);
        self.background(&node.style, rect, &base, px);
        if let Some(nine) = &el.nine {
            self.nine_patch(nine, node.rect, &base, px);
        }
        if let Some(image) = &el.image {
            let picture = image.for_state(crate::layout::widget_state(el));
            self.image(image, picture, node.rect, &base, px);
        }
        if let Some(progress) = &el.progress {
            self.progress(progress, node, &base, px);
        }
        if let Some(sep) = &el.separator {
            self.push(
                px.rect(separator_rect(sep, node.rect)),
                UiPaint::Solid(sep.color),
                &base,
            );
        }
        if let (Some(t), Some(block)) = (&el.text, text) {
            self.text(t, block, node, &base, px);
        }
    }

    fn push(&mut self, rect: [f32; 4], paint: UiPaint, base: &Base) -> &mut UiQuad {
        let mut quad = UiQuad::new(rect, paint);
        quad.clip = base.clip;
        quad.opacity = base.opacity;
        self.list.quads.push(quad);
        self.list.quads.last_mut().unwrap_or_else(|| unreachable!())
    }

    fn background(&mut self, style: &ResolvedStyle, rect: [f32; 4], base: &Base, px: &Px) {
        if style.background.is_none() && style.border.is_none() {
            return;
        }
        let paint = match &style.background {
            Some(Background::Material {
                material,
                texture,
                tint,
            }) => self.material_paint(material, texture.as_ref(), *tint, rect),
            Some(b) => background_paint(b, as_rect(rect)),
            None => UiPaint::None,
        };
        let quad = self.push(rect, paint, base);
        quad.radius = style.radius.map(|r| px.len(r));
        if let Some(border) = style.border {
            quad.border = px.len(border.width);
            quad.border_color = border.color;
            quad.border_blend = border.blend;
        }
    }

    /// A UI material over `rect` (pixels) as a texture paint: drawn by the renderer when it can
    /// (M21 21.61), else baked (M21 21.40); nothing when the material is missing or can't be drawn.
    fn material_paint(
        &mut self,
        material: &AssetRef,
        texture: Option<&AssetRef>,
        tint: [f32; 4],
        rect: [f32; 4],
    ) -> UiPaint {
        let Some(m) = self.assets.material(material) else {
            return UiPaint::None;
        };
        let input = crate::material::BakeIn {
            texture,
            tint,
            rect,
            viewport: self.viewport,
            time: self.time,
        };
        // A post-process material switches on a full-screen pass under the UI (M21 21.61).
        if m.domain == concordia_assets::MaterialDomain::PostProcess {
            if self.gpu_materials {
                self.list
                    .post
                    .push(crate::material::fill_of(material, &input));
            }
            return UiPaint::None;
        }
        let identity = blake3::hash(format!("{material}|{rect:?}").as_bytes());
        let mut id = [0u8; 8];
        id.copy_from_slice(&identity.as_bytes()[..8]);
        let key = u64::from_le_bytes(id) & !ATLAS_KEY;
        let ui_texture = match self.gpu_materials && crate::material::gpu_drawable(&m, &input) {
            true => crate::material::gpu_fill(material, &input, key),
            false => {
                let Some((generation, image)) = crate::material::baked(&m, &input, self.assets)
                else {
                    return UiPaint::None;
                };
                UiTexture {
                    key,
                    generation,
                    width: image.width,
                    height: image.height,
                    format: UiTextureFormat::Rgba8Srgb,
                    pixels: image.pixels.clone(),
                    material: None,
                }
            }
        };
        let index = self.list.textures.len() as u32;
        self.list.textures.push(ui_texture);
        UiPaint::Texture {
            texture: index,
            uv: [0.0, 0.0, 1.0, 1.0],
            tint: [1.0; 4],
        }
    }

    /// The texture index and data for an image, uploaded once per list.
    fn texture(&mut self, image: &AssetRef) -> Option<(u32, Arc<ImageData>)> {
        let key = image.to_string();
        if let Some(hit) = self.images.get(&key) {
            return hit.clone();
        }
        let found = self.assets.image(image).map(|data| {
            let index = self.list.textures.len() as u32;
            let hash = blake3::hash(key.as_bytes());
            let mut id = [0u8; 8];
            id.copy_from_slice(&hash.as_bytes()[..8]);
            self.list.textures.push(UiTexture {
                key: u64::from_le_bytes(id) & !ATLAS_KEY,
                generation: 0,
                width: data.width,
                height: data.height,
                format: if data.srgb {
                    UiTextureFormat::Rgba8Srgb
                } else {
                    UiTextureFormat::Rgba8Linear
                },
                pixels: data.pixels.clone(),
                material: None,
            });
            (index, data)
        });
        self.images.insert(key, found.clone());
        found
    }

    fn textured(
        &mut self,
        pieces: Vec<(Rect, [f32; 4])>,
        texture: u32,
        tint: [f32; 4],
        base: &Base,
        px: &Px,
    ) {
        for (r, uv) in pieces {
            self.push(px.rect(r), UiPaint::Texture { texture, uv, tint }, base);
        }
    }

    /// `image` drawn with `picture` (its own, or its widget state's).
    fn image(&mut self, image: &UiImage, picture: &AssetRef, rect: Rect, base: &Base, px: &Px) {
        let Some((texture, data)) = self.texture(picture) else {
            return;
        };
        let Some((size, uv)) = region(&data, image.region) else {
            return;
        };
        let mut pieces = image_quads(image.mode, rect, size, uv, [image.flip_h, image.flip_v]);
        if image.region.is_some() {
            pieces = pieces
                .into_iter()
                .map(|(r, uv)| (r, half_texel_inset(uv, data.size())))
                .collect();
        }
        self.textured(pieces, texture, image.tint, base, px);
    }

    fn nine_patch(&mut self, nine: &UiNinePatch, rect: Rect, base: &Base, px: &Px) {
        let Some((texture, data)) = self.texture(&nine.image) else {
            return;
        };
        let [x, y, w, h] = nine
            .region
            .unwrap_or([0, 0, data.width, data.height])
            .map(|v| v as f32);
        let [l, t, r, b] = nine.margins.map(|v| v as f32);
        if l + r > w || t + b > h || x + w > data.width as f32 || y + h > data.height as f32 {
            return;
        }
        let pieces = nine_patch_quads(
            rect,
            [x, y, w, h],
            data.size(),
            [l, t, r, b],
            [nine.axis_h, nine.axis_v],
            nine.draw_center,
        );
        let inset = pieces
            .into_iter()
            .map(|(r, uv)| (r, half_texel_inset(uv, data.size())))
            .collect();
        self.textured(inset, texture, nine.tint, base, px);
    }

    fn progress(&mut self, progress: &UiProgress, node: &NodeLayout, base: &Base, px: &Px) {
        let rect = px.rect(node.rect);
        let radius = node.style.radius.map(|r| px.len(r));
        let fill = progress_fill(progress, node.rect);
        let mask = |m: UiMask| match m {
            UiMask::Angular {
                center,
                start,
                cw,
                ccw,
            } => UiMask::Angular {
                center: px.point(center),
                start,
                cw,
                ccw,
            },
            UiMask::None => UiMask::None,
        };
        if let Some(fill_texture) = &progress.progress {
            let full = [0.0, 0.0, 1.0, 1.0];
            if let Some((t, _)) = progress.under.as_ref().and_then(|u| self.texture(u)) {
                self.push(
                    rect,
                    UiPaint::Texture {
                        texture: t,
                        uv: full,
                        tint: [1.0; 4],
                    },
                    base,
                );
            }
            if let (Some((t, _)), Some((r, uv, m))) = (self.texture(fill_texture), fill) {
                self.push(
                    px.rect(r),
                    UiPaint::Texture {
                        texture: t,
                        uv,
                        tint: progress.tint,
                    },
                    base,
                )
                .mask = mask(m);
            }
            if let Some((t, _)) = progress.over.as_ref().and_then(|o| self.texture(o)) {
                self.push(
                    rect,
                    UiPaint::Texture {
                        texture: t,
                        uv: full,
                        tint: [1.0; 4],
                    },
                    base,
                );
            }
            return;
        }
        if let Some(track) = &progress.track {
            self.push(rect, background_paint(track, as_rect(rect)), base)
                .radius = radius;
        }
        if let (Some(bar), Some((r, _, m))) = (&progress.bar, fill) {
            let quad = self.push(px.rect(r), background_paint(bar, as_rect(rect)), base);
            quad.radius = radius;
            quad.mask = mask(m);
        }
    }

    fn text(&mut self, text: &UiText, block: &TextBlock, node: &NodeLayout, base: &Base, px: &Px) {
        let content = node.content;
        let dy = match text.valign {
            VAlign::Top => 0.0,
            VAlign::Center => (content.h - block.height) / 2.0,
            VAlign::Bottom => content.h - block.height,
        };
        let base = match text.overflow {
            Overflow::Clip => base.within(px.clip(content)),
            _ => *base,
        };
        self.glyphs(block, [content.x, content.y + dy], &base, px);
        for (r, run) in &block.decorations {
            let color = block.colors.get(*run as usize).copied().unwrap_or([1.0; 4]);
            let line = Rect::new(content.x + r[0], content.y + dy + r[1], r[2], r[3]);
            self.push(px.rect(line), UiPaint::Solid(color), &base);
        }
    }

    /// A text block's glyphs with their top left at `origin` (UI space).
    fn glyphs(&mut self, block: &TextBlock, origin: [f32; 2], base: &Base, px: &Px) {
        let place = |p: [f32; 2]| px.point([origin[0] + p[0], origin[1] + p[1]]);
        self.placed_glyphs(block, &place, px.map.scale[1] * px.scale, base, None);
    }

    /// A text block's glyphs filled with one `color` (its shadow and outline as styled).
    fn tinted_glyphs(
        &mut self,
        block: &TextBlock,
        origin: [f32; 2],
        color: [f32; 4],
        base: &Base,
        px: &Px,
    ) {
        let place = |p: [f32; 2]| px.point([origin[0] + p[0], origin[1] + p[1]]);
        self.placed_glyphs(block, &place, px.map.scale[1] * px.scale, base, Some(color));
    }

    /// A text block's glyphs, each placed in pixels by `place` (from block coordinates) and
    /// rasterized at `size_scale` pixels per block unit: its shadow, then its outline, then the
    /// glyphs themselves (M21 21.40), so each layer lies under the next; `fill` colours every
    /// glyph (none: each run's colour).
    fn placed_glyphs(
        &mut self,
        block: &TextBlock,
        place: &dyn Fn([f32; 2]) -> [f32; 2],
        size_scale: f32,
        base: &Base,
        fill: Option<[f32; 4]>,
    ) {
        let pass = |offset: [f32; 2], outline: f32, color: Option<[f32; 4]>| GlyphPass {
            offset: [offset[0] * size_scale, offset[1] * size_scale],
            outline: outline * size_scale,
            color,
        };
        if let Some(shadow) = block.shadow {
            let shadow = pass(shadow.offset, shadow.outline, Some(shadow.color));
            self.glyph_pass(block, place, size_scale, base, &shadow);
        }
        if let Some(outline) = block.outline {
            let outline = pass([0.0; 2], outline.width, Some(outline.color));
            self.glyph_pass(block, place, size_scale, base, &outline);
        }
        self.glyph_pass(block, place, size_scale, base, &pass([0.0; 2], 0.0, fill));
    }

    /// One layer of a text block's glyphs: shifted, dilated and coloured as `layer` says.
    fn glyph_pass(
        &mut self,
        block: &TextBlock,
        place: &dyn Fn([f32; 2]) -> [f32; 2],
        size_scale: f32,
        base: &Base,
        layer: &GlyphPass,
    ) {
        let mut counts = vec![0u32; block.effects.len()];
        for g in &block.glyphs {
            let fx = self.glyph_fx(block, g, &mut counts);
            let [x, y] = place([g.x + fx.offset[0], g.y + fx.offset[1]]);
            let Some(font) = block.fonts.get(g.font as usize) else {
                continue;
            };
            let pen = [x + layer.offset[0], y + layer.offset[1]];
            let size = g.size * size_scale;
            let Some((slot, rect, uv)) =
                self.atlas
                    .outlined_quad(font, g.id, size, pen, layer.outline)
            else {
                continue;
            };
            let texture = self.page(slot.page);
            let color = match layer.color {
                Some(c) => fx.layer(c),
                None => fx.fill(
                    block
                        .colors
                        .get(g.run as usize)
                        .copied()
                        .unwrap_or([1.0; 4]),
                ),
            };
            self.push(rect, UiPaint::Glyph { texture, uv, color }, base);
        }
    }

    /// What `g`'s run's effects do to it now (M21 21.43); `counts` numbers glyphs per run.
    fn glyph_fx(&self, block: &TextBlock, g: &PlacedGlyph, counts: &mut [u32]) -> GlyphFx {
        let run = g.run as usize;
        let (Some(effects), Some(count)) = (block.effects.get(run), counts.get_mut(run)) else {
            return GlyphFx::default();
        };
        let index = *count;
        *count += 1;
        if effects.is_empty() {
            return GlyphFx::default();
        }
        let at = GlyphAt {
            index,
            x: g.x,
            time: self.time,
        };
        glyph_fx(effects, at)
    }

    /// The texture index of atlas page `page` (its pixels are filled in at the end).
    fn page(&mut self, page: u32) -> u32 {
        if let Some(i) = self.pages.get(&page) {
            return *i;
        }
        let index = self.list.textures.len() as u32;
        self.list.textures.push(UiTexture {
            key: ATLAS_KEY | u64::from(page),
            generation: 0,
            width: 0,
            height: 0,
            format: UiTextureFormat::R8,
            pixels: Arc::from(Vec::new()),
            material: None,
        });
        self.pages.insert(page, index);
        index
    }

    fn bounds(&mut self, layout: &UiLayout, scale: f32) {
        let base = Base {
            clip: unbounded(),
            opacity: 1.0,
        };
        for root in &layout.roots {
            let px = Px {
                map: root.map,
                scale,
            };
            for id in layout
                .order
                .iter()
                .filter(|id| layout.nodes[*id].root == root.entity)
            {
                let quad = self.push(px.rect(layout.nodes[id].rect), UiPaint::None, &base);
                quad.border = 1.0;
                quad.border_color = BOUNDS_COLOR;
            }
        }
    }

    fn finish(mut self) -> UiDrawList {
        for (page, index) in &self.pages {
            if let (Some(p), Some(t)) = (
                self.atlas.pages().get(*page as usize),
                self.list.textures.get_mut(*index as usize),
            ) {
                t.generation = p.generation;
                t.width = p.width;
                t.height = p.height;
                t.pixels = Arc::from(p.pixels.as_slice());
            }
        }
        self.list
    }
}

/// What every quad of a node shares.
#[derive(Debug, Clone, Copy)]
struct Base {
    clip: [f32; 4],
    opacity: f32,
}

impl Base {
    /// The same, its clip cut to `[x0, y0, x1, y1]`.
    fn within(self, [x0, y0, x1, y1]: [f32; 4]) -> Base {
        let c = self.clip;
        Base {
            clip: [c[0].max(x0), c[1].max(y0), c[2].min(x1), c[3].min(y1)],
            ..self
        }
    }
}

/// `uv` pulled in by half a texel on each side, so linear filtering never samples the
/// neighbouring slice (a mirrored rect stays mirrored; a rect under a texel wide is kept).
pub fn half_texel_inset(uv: [f32; 4], texture: [f32; 2]) -> [f32; 4] {
    let inset = |a: f32, b: f32, size: f32| {
        let half = 0.5 / size.max(1.0);
        match (b - a).abs() > 2.0 * half {
            true if b > a => (a + half, b - half),
            true => (a - half, b + half),
            false => (a, b),
        }
    };
    let (u0, u1) = inset(uv[0], uv[2], texture[0]);
    let (v0, v1) = inset(uv[1], uv[3], texture[1]);
    [u0, v0, u1, v1]
}

/// An image region's pixel size and UV rect (`None` when it lies outside the image).
fn region(data: &ImageData, region: Option<[u32; 4]>) -> Option<([f32; 2], [f32; 4])> {
    let [x, y, w, h] = region.unwrap_or([0, 0, data.width, data.height]);
    if x + w > data.width || y + h > data.height || w == 0 || h == 0 {
        return None;
    }
    let (tw, th) = (data.width as f32, data.height as f32);
    Some((
        [w as f32, h as f32],
        [
            x as f32 / tw,
            y as f32 / th,
            (x + w) as f32 / tw,
            (y + h) as f32 / th,
        ],
    ))
}
