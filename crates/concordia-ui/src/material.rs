//! UI materials (M21 21.40, ADR-0455): a box filled by a `Ui`-domain material (Unreal's widget
//! material brush, Godot's `CanvasItem.material`). With a renderer the GPU draws the material
//! into the box's texture each frame, Slang and all (M21 21.61, ADR-0496); otherwise it runs once
//! per pixel of the box on the CPU (`concordia_material::ui_color`, the graph's oracle; a
//! hand-written Slang material runs its stand-in graph). Bakes are kept under a key of everything
//! they read, so a still widget is evaluated once.

use std::sync::Arc;

use concordia_api::{UiMaterialFill, UiTexture, UiTextureFormat};
use concordia_assets::{
    AssetRef, AssetSource, MAX_DRAW_SIZE, Material, MaterialDomain, MaterialPainter, TextureData,
    TextureFormat,
};
use concordia_material::{MaterialProgram, SceneTexture, texture_sampler, ui_color};
use concordia_material_graph::UiIn;
use concordia_render_types::tonemap::srgb_encode;

use crate::assets::{ImageData, UiAssets};

/// The texture parameter a UI material reads the widget's picture from (Godot's `TEXTURE`).
pub const UI_TEXTURE: &str = "ui_texture";

/// The most texels a bake has on a side (larger boxes are drawn from it, filtered).
pub const MAX_BAKE: u32 = 512;

/// What one bake reads besides the material.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BakeIn<'a> {
    /// The widget's picture (`None`: the material's own `ui_texture`).
    pub texture: Option<&'a AssetRef>,
    /// The tint the material reads.
    pub tint: [f32; 4],
    /// The box in target pixels, `[x, y, w, h]`.
    pub rect: [f32; 4],
    /// The target's size in pixels.
    pub viewport: [f32; 2],
    /// Simulated seconds.
    pub time: f32,
}

impl BakeIn<'_> {
    /// The bake's texel counts: the box's pixels, 1..=[`MAX_BAKE`] on each side.
    pub fn resolution(&self) -> [u32; 2] {
        [self.rect[2], self.rect[3]].map(|v| {
            let v = if v.is_finite() { v.ceil() } else { 1.0 };
            (v.max(1.0) as u32).min(MAX_BAKE)
        })
    }
}

/// The bake's cache key: the material's content, the picture, the tint, the box, the viewport and
/// (only when the material reads it) the time.
pub fn bake_key(material: &Material, input: &BakeIn<'_>) -> u64 {
    let mut h = blake3::Hasher::new();
    let content = serde_json::to_string(material).unwrap_or_default();
    h.update(content.as_bytes());
    h.update(
        input
            .texture
            .map(|t| t.to_string())
            .unwrap_or_default()
            .as_bytes(),
    );
    for v in input.tint.iter().chain(&input.rect).chain(&input.viewport) {
        h.update(&v.to_bits().to_le_bytes());
    }
    if content.contains("\"input.time\"") {
        h.update(&input.time.to_bits().to_le_bytes());
    }
    let mut id = [0u8; 8];
    id.copy_from_slice(&h.finalize().as_bytes()[..8]);
    u64::from_le_bytes(id)
}

/// The material's pixels over the box (sRGB RGBA8, straight alpha), or why it can't be drawn.
pub fn bake(
    material: &Material,
    input: &BakeIn<'_>,
    assets: &mut dyn UiAssets,
) -> Result<ImageData, String> {
    let mut image = |r: &AssetRef| assets.image(r).map(|i| texture_data(&i));
    let [width, height] = input.resolution();
    Ok(ImageData {
        width,
        height,
        srgb: true,
        pixels: run(
            material,
            (input, [width, height]),
            &mut image,
            TextureFormat::Rgba8Srgb,
        )?
        .into(),
    })
}

/// Whether the renderer can draw `material` over `input`'s box itself (M21 21.61): a `Ui`
/// material with no widget picture swapped in as its `ui_texture` (only the bake swaps it).
pub(crate) fn gpu_drawable(material: &Material, input: &BakeIn<'_>) -> bool {
    material.domain == MaterialDomain::Ui && input.texture.is_none()
}

/// The texture the renderer draws `material` into over `input`'s box (M21 21.61; Unreal's Slate
/// material brush): the box's pixels up to [`MAX_DRAW_SIZE`] a side, re-made when that
/// size changes (its generation).
pub(crate) fn gpu_fill(material: &AssetRef, input: &BakeIn<'_>, key: u64) -> UiTexture {
    let [width, height] = [input.rect[2], input.rect[3]].map(|v| {
        let v = if v.is_finite() { v.ceil() } else { 1.0 };
        (v.max(1.0) as u32).min(MAX_DRAW_SIZE)
    });
    UiTexture {
        key,
        generation: u64::from(width) << 32 | u64::from(height),
        width,
        height,
        format: UiTextureFormat::Rgba8Srgb,
        pixels: Arc::from(Vec::new()),
        material: Some(fill_of(material, input)),
    }
}

/// What the renderer draws `material` with over `input`'s box, or over the screen for a
/// post-process material (M21 21.61).
pub(crate) fn fill_of(material: &AssetRef, input: &BakeIn<'_>) -> UiMaterialFill {
    UiMaterialFill {
        material: material.to_string(),
        tint: input.tint,
        rect: input.rect,
        viewport: input.viewport,
        time: input.time,
    }
}

/// Runs a `Ui` material over `input` at `[w, h]` texels, reading its textures through `image`:
/// rows from the top in `format` (RGBA8 sRGB-encoded or linear, or RGBA16F linear, M21 21.62;
/// alpha straight, never encoded).
fn run(
    material: &Material,
    (input, [w, h]): (&BakeIn<'_>, [u32; 2]),
    image: &mut dyn FnMut(&AssetRef) -> Option<TextureData>,
    format: TextureFormat,
) -> Result<Vec<u8>, String> {
    if material.domain != MaterialDomain::Ui {
        return Err(format!(
            "a UI box takes a Ui-domain material, not a {:?} one",
            material.domain
        ));
    }
    let mut material = material.clone();
    if let Some(texture) = input.texture
        && material.parameters().contains_key(UI_TEXTURE)
    {
        let value = serde_json::Value::String(texture.to_string());
        material.set_parameter(UI_TEXTURE, &value)?;
    }
    let program = MaterialProgram::compile(&material).map_err(|e| e.to_string())?;
    let textures: Vec<Option<SceneTexture>> = program
        .shader_textures()
        .iter()
        .map(|r| image(r).and_then(|t| SceneTexture::new(&t).ok()))
        .collect();
    let sample = texture_sampler(&textures);
    let [x0, y0, rw, rh] = input.rect;
    let mut pixels = Vec::with_capacity(w as usize * h as usize * format.bytes_per_pixel());
    for y in 0..h {
        for x in 0..w {
            let uv = [(x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32];
            let at = UiIn {
                uv,
                size: [rw, rh],
                tint: input.tint,
                pixel: [x0 + uv[0] * rw, y0 + uv[1] * rh],
                viewport: input.viewport,
                time: input.time,
            };
            texel(&mut pixels, ui_color(&program, &at, &sample), format);
        }
    }
    Ok(pixels)
}

/// Appends straight-alpha linear colour `c` as one texel of `format`.
fn texel(pixels: &mut Vec<u8>, c: [f32; 4], format: TextureFormat) {
    let unorm = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    match format {
        TextureFormat::Rgba16Float => {
            for v in c {
                pixels.extend(half::f16::from_f32(v).to_le_bytes());
            }
        }
        TextureFormat::Rgba8Srgb => {
            pixels.extend([c[0], c[1], c[2]].map(|v| unorm(srgb_encode(v))));
            pixels.push(unorm(c[3]));
        }
        _ => pixels.extend(c.map(unorm)),
    }
}

/// Draws `Ui` materials into render targets (M21 21.49; Unreal's
/// `DrawMaterialToRenderTarget`): the bake's CPU evaluation over the whole target, its UV
/// spanning the texture and its size the texture's. The UI module gives the play world one; with
/// a renderer the GPU draws instead (M21 21.57) and this is the fallback and its oracle.
#[derive(Debug, Clone, Copy, Default)]
pub struct UiPainter;

impl MaterialPainter for UiPainter {
    fn paint(
        &self,
        material: &Material,
        size: [u32; 2],
        format: TextureFormat,
        time: f32,
        textures: &mut dyn AssetSource,
    ) -> Result<TextureData, String> {
        concordia_assets::check_drawable(material, format)?;
        concordia_assets::check_draw_size(size)?;
        let [w, h] = size.map(|v| v as f32);
        let input = BakeIn {
            texture: None,
            tint: [1.0; 4],
            rect: [0.0, 0.0, w, h],
            viewport: [w, h],
            time,
        };
        let mut image = |r: &AssetRef| textures.texture(r).ok();
        Ok(TextureData {
            width: size[0],
            height: size[1],
            format,
            mips: vec![run(material, (&input, size), &mut image, format)?],
        })
    }
}

/// A cached bake or a new one (kept for the next frame); `None` when it can't be drawn.
pub(crate) fn baked(
    material: &Material,
    input: &BakeIn<'_>,
    assets: &mut dyn UiAssets,
) -> Option<(u64, Arc<ImageData>)> {
    let key = bake_key(material, input);
    if let Some(hit) = assets.baked(key) {
        return Some((key, hit));
    }
    match bake(material, input, assets) {
        Ok(image) => {
            let image = Arc::new(image);
            assets.keep_baked(key, image.clone());
            Some((key, image))
        }
        Err(why) => {
            tracing::warn!(target: "concordia::ui", "UI material not drawn: {why}");
            None
        }
    }
}

fn texture_data(image: &ImageData) -> TextureData {
    TextureData {
        width: image.width,
        height: image.height,
        format: match image.srgb {
            true => TextureFormat::Rgba8Srgb,
            false => TextureFormat::Rgba8Linear,
        },
        mips: vec![image.pixels.to_vec()],
    }
}
