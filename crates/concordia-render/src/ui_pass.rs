//! The UI pass's data (ADR-0060): each `UiQuad` packed into 48 floats and each gradient stop into
//! 8, read by `ui.slang` through bindless buffers; and the UI's textures, cached on the GPU by
//! `(key, generation)`. Float 39 holds flags: [`FLAG_ANGULAR_MASK`], [`FLAG_BORDER_BLEND`].
//! A triangle (paint kind 6, M21 21.31) packs its corners, colors and uvs over the rect paint's
//! fields: corners 8–13, colors 14–25, uvs 26–31, 36 bindless texture, 37 textured.
//! Floats 40–45 are the quad's drawn-pixel transform (M21 21.49, a widget's render transform:
//! columns `[x.x, x.y, y.x, y.y, origin.x, origin.y]`); 46 and 47 pad.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use concordia_api::{
    UiBlend, UiDrawList, UiMask, UiMaterialFill, UiPaint, UiQuad, UiStop, UiTexture,
    UiTextureFormat,
};
use concordia_assets::{TextureData, TextureFormat};
use concordia_rhi::{Device, Texture, TextureUsage};

use crate::gpu::Uploads;

/// Floats per quad.
pub const UI_QUAD_FLOATS: usize = 48;
/// Floats per gradient stop.
pub const UI_STOP_FLOATS: usize = 8;
/// Quad flag: the angular mask applies.
pub const FLAG_ANGULAR_MASK: u32 = 1;
/// Quad flag: the border fades into the fill.
pub const FLAG_BORDER_BLEND: u32 = 2;

/// Push constants for the UI draw (mirrors `UiPush` in `ui.slang`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct UiPush {
    /// Bindless index of the quads.
    pub quads: u32,
    /// Bindless index of the stops.
    pub stops: u32,
    /// Target width in pixels.
    pub width: f32,
    /// Target height in pixels.
    pub height: f32,
    /// The draw's first quad (M21 21.93: one draw per blend run).
    pub first: u32,
    /// Bit [`UI_PUSH_SRGB`]: write sRGB-encoded colour (M21 21.96).
    pub flags: u32,
}

/// `UiPush.flags`: the UI blends in sRGB-encoded colour (M21 21.96).
pub const UI_PUSH_SRGB: u32 = 1;

concordia_shaders::shader_struct!(UiPush {
    quads,
    stops,
    width,
    height,
    first,
    flags
});

impl UiPush {
    /// The push-constant bytes.
    pub fn bytes(&self) -> Vec<u8> {
        [
            self.quads.to_le_bytes(),
            self.stops.to_le_bytes(),
            self.width.to_le_bytes(),
            self.height.to_le_bytes(),
            self.first.to_le_bytes(),
            self.flags.to_le_bytes(),
        ]
        .concat()
    }
}

/// The RHI blend a UI blend draws with: the shader writes premultiplied colour, so a mix is
/// premultiplied over, an add `dst + c·a` and a subtract `dst − c·a` (M21 21.93).
pub fn blend_mode(blend: UiBlend) -> concordia_rhi::BlendMode {
    match blend {
        UiBlend::Mix => concordia_rhi::BlendMode::PremultipliedAlpha,
        UiBlend::Add => concordia_rhi::BlendMode::Additive,
        UiBlend::Subtract => concordia_rhi::BlendMode::Subtract,
    }
}

/// `list`'s quads as runs of one blend, in draw order: each run's blend and quad range.
pub fn blend_runs(list: &UiDrawList) -> Vec<(UiBlend, Range<u32>)> {
    let mut runs: Vec<(UiBlend, Range<u32>)> = Vec::new();
    for (i, q) in list.quads.iter().enumerate() {
        let i = i as u32;
        match runs.last_mut() {
            Some((blend, range)) if *blend == q.blend => range.end = i + 1,
            _ => runs.push((q.blend, i..i + 1)),
        }
    }
    runs
}

/// Packs `list`'s quads and stops; `textures` is each list texture's bindless index.
pub fn encode_ui(list: &UiDrawList, textures: &[u32]) -> (Vec<f32>, Vec<f32>) {
    let mut quads = Vec::with_capacity(list.quads.len() * UI_QUAD_FLOATS);
    let mut stops = Vec::new();
    for quad in &list.quads {
        quads.extend(encode_quad(quad, textures, &mut stops));
    }
    (quads, stops)
}

/// One quad's 48 floats, appending its gradient stops to `stops`.
fn encode_quad(q: &UiQuad, textures: &[u32], stops: &mut Vec<f32>) -> [f32; UI_QUAD_FLOATS] {
    let mut f = [0.0f32; UI_QUAD_FLOATS];
    let mut flags = 0u32;
    f[0..4].copy_from_slice(&q.rect);
    f[4..8].copy_from_slice(&q.clip);
    f[8..12].copy_from_slice(&q.radius);
    f[12..16].copy_from_slice(&q.border_color);
    f[33] = q.border;
    f[34] = q.opacity;
    f[40..46].copy_from_slice(&q.transform);
    let bindless = |t: u32| textures.get(t as usize).copied().unwrap_or(0) as f32;
    let mut gradient =
        |f: &mut [f32; UI_QUAD_FLOATS], kind: f32, a: [f32; 2], b: [f32; 2], list: &[UiStop]| {
            f[24..26].copy_from_slice(&a);
            f[26..28].copy_from_slice(&b);
            f[35] = kind;
            f[37] = (stops.len() / UI_STOP_FLOATS) as f32;
            f[38] = list.len() as f32;
            for stop in list {
                stops.extend([stop.offset, 0.0, 0.0, 0.0]);
                stops.extend(stop.color);
            }
        };
    match &q.paint {
        UiPaint::None => {}
        UiPaint::Solid(color) => {
            f[16..20].copy_from_slice(color);
            f[35] = 1.0;
        }
        UiPaint::Linear { from, to, stops } => gradient(&mut f, 2.0, *from, *to, stops),
        UiPaint::Radial {
            center,
            radius,
            stops,
        } => gradient(&mut f, 3.0, *center, *radius, stops),
        UiPaint::Texture { texture, uv, tint } => {
            f[16..20].copy_from_slice(tint);
            f[20..24].copy_from_slice(uv);
            f[35] = 4.0;
            f[36] = bindless(*texture);
        }
        UiPaint::Glyph { texture, uv, color } => {
            f[16..20].copy_from_slice(color);
            f[20..24].copy_from_slice(uv);
            f[35] = 5.0;
            f[36] = bindless(*texture);
        }
        UiPaint::Triangle {
            points,
            colors,
            uvs,
            texture,
        } => {
            encode_triangle(&mut f, points, colors, uvs);
            if let Some(t) = texture {
                f[36] = bindless(*t);
                f[37] = 1.0;
            }
            f[39] = 0.0;
            return f;
        }
    }
    if let UiMask::Angular {
        center,
        start,
        cw,
        ccw,
    } = q.mask
    {
        f[28..32].copy_from_slice(&[center[0], center[1], start, cw]);
        f[32] = ccw;
        flags |= FLAG_ANGULAR_MASK;
    }
    if q.border_blend {
        flags |= FLAG_BORDER_BLEND;
    }
    f[39] = flags as f32;
    f
}

/// A triangle's floats: corners 8–13, colors 14–25, uvs 26–31, kind 6 (37: textured).
fn encode_triangle(
    f: &mut [f32; UI_QUAD_FLOATS],
    points: &[[f32; 2]; 3],
    colors: &[[f32; 4]; 3],
    uvs: &[[f32; 2]; 3],
) {
    for i in 0..3 {
        f[8 + 2 * i..10 + 2 * i].copy_from_slice(&points[i]);
        f[14 + 4 * i..18 + 4 * i].copy_from_slice(&colors[i]);
        f[26 + 2 * i..28 + 2 * i].copy_from_slice(&uvs[i]);
    }
    f[33] = 0.0;
    f[35] = 6.0;
}

/// The UI's textures on the GPU, by key: (generation, texture, bindless index); `drawn` are the
/// keys of those a material draws into (M21 21.61), dropped when a frame no longer has them.
#[derive(Debug, Default)]
pub(crate) struct UiTextures {
    cached: BTreeMap<u64, (u64, Texture, u32)>,
    drawn: BTreeSet<u64>,
}

/// A UI texture a `Ui` material is drawn into this frame (M21 21.61).
#[derive(Debug, Clone)]
pub(crate) struct UiFill {
    /// The texture (a render target).
    pub(crate) texture: Texture,
    /// Its texels.
    pub(crate) size: [u32; 2],
    /// What to draw.
    pub(crate) fill: UiMaterialFill,
}

impl UiTextures {
    /// Each of `list`'s textures' bindless index, uploading new or changed ones through `up`, and
    /// the textures materials draw into this frame; replaced textures go to `retired`.
    pub(crate) fn prepare(
        &mut self,
        device: &dyn Device,
        up: &mut Uploads,
        list: &UiDrawList,
        retired: &mut Vec<Texture>,
    ) -> Result<(Vec<u32>, Vec<UiFill>), crate::RenderError> {
        let mut out = Vec::with_capacity(list.textures.len());
        let mut fills = Vec::new();
        for t in &list.textures {
            let (texture, index) = match self.cached.get(&t.key) {
                Some((generation, texture, index)) if *generation == t.generation => {
                    (*texture, *index)
                }
                _ => self.upload(device, up, t, retired)?,
            };
            if let Some(fill) = &t.material {
                fills.push(UiFill {
                    texture,
                    size: [t.width, t.height],
                    fill: fill.clone(),
                });
            }
            out.push(index);
        }
        self.drop_undrawn(&fills, retired);
        Ok((out, fills))
    }

    /// Uploads `t` (a render target of zeros when a material draws it) and caches it.
    fn upload(
        &mut self,
        device: &dyn Device,
        up: &mut Uploads,
        t: &UiTexture,
        retired: &mut Vec<Texture>,
    ) -> Result<(Texture, u32), crate::RenderError> {
        let format = match t.format {
            UiTextureFormat::Rgba8Srgb => TextureFormat::Rgba8Srgb,
            UiTextureFormat::Rgba8Linear => TextureFormat::Rgba8Linear,
            UiTextureFormat::R8 => TextureFormat::R8,
        };
        let (pixels, usage) = match t.material {
            Some(_) => (
                vec![0; t.width as usize * t.height as usize * format.bytes_per_pixel()],
                TextureUsage::RENDER_TARGET,
            ),
            None => (t.pixels.to_vec(), TextureUsage::empty()),
        };
        let data = TextureData {
            width: t.width,
            height: t.height,
            format,
            mips: vec![pixels],
        };
        let texture = up.texture_with(device, &data, "ui texture", usage)?;
        let index = device.texture_index(texture)?.0;
        if let Some((_, old, _)) = self.cached.insert(t.key, (t.generation, texture, index)) {
            retired.push(old);
        }
        if t.material.is_some() {
            self.drawn.insert(t.key);
        }
        Ok((texture, index))
    }

    /// Retires the material-drawn textures this frame's `fills` no longer use (a moved or gone box).
    fn drop_undrawn(&mut self, fills: &[UiFill], retired: &mut Vec<Texture>) {
        let used: BTreeSet<Texture> = fills.iter().map(|f| f.texture).collect();
        let cached = &mut self.cached;
        self.drawn.retain(|key| match cached.get(key) {
            Some((_, texture, _)) if used.contains(texture) => true,
            _ => {
                if let Some((_, texture, _)) = cached.remove(key) {
                    retired.push(texture);
                }
                false
            }
        });
    }

    /// Frees every cached texture.
    pub(crate) fn destroy(&mut self, device: &dyn Device) {
        for (_, (_, texture, _)) in std::mem::take(&mut self.cached) {
            device.destroy_texture(texture);
        }
    }
}
