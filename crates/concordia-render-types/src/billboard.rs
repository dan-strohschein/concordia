//! Billboards and 3D text (M21 21.19, ADR-0444): camera-facing quads drawn with a texture or a
//! material (Unreal's Billboard and Material Billboard components, Godot's `Sprite3D`), and world
//! text from the UI's glyph atlas (Unreal's Text Render component, Godot's `Label3D`). Both are
//! drawn as ordinary depth-tested surfaces (see [`crate::sprite`]).

use concordia_assets::{AlphaMode, AssetRef, TextureFilter};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// The longest 3D text, in bytes.
pub const MAX_TEXT_BYTES: usize = 4096;
/// The largest size or offset, in world units.
const MAX_EXTENT: f32 = 1.0e4;

/// How a billboard or 3D text turns toward the camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "BillboardFacing")] // Sparx's particle `Facing` is registered too.
pub enum Facing {
    /// Parallel to the view plane, turning with the camera (Godot's `BILLBOARD_ENABLED`).
    #[default]
    Camera,
    /// Turns about world Y only, upright (cylindrical; Godot's `BILLBOARD_FIXED_Y`).
    AxisY,
    /// Fixed in the world: the entity's own rotation, facing its +Z.
    Fixed,
}

/// Where 3D text sits across its entity's origin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, Reflect)]
pub enum HorizontalAlign {
    /// Lines start at the origin.
    Left,
    /// Lines are centred on the origin.
    #[default]
    Center,
    /// Lines end at the origin.
    Right,
}

/// A quad facing the camera, drawn with a texture (an unlit sprite) or a material.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Rendering", default, validate = Self::validate)]
#[serde(default, deny_unknown_fields)]
pub struct Billboard {
    /// The material drawn (none: a sprite material from `texture`, `alpha_mode`, `shaded` and
    /// `double_sided`; given, the material keeps its own blending, lighting and culling).
    pub material: Option<AssetRef>,
    /// The image drawn (its slabs' base colour texture when a material is given).
    pub texture: Option<AssetRef>,
    /// The part of the texture shown: u, v, width, height in UV units (none: all of it).
    pub region: Option<[f32; 4]>,
    /// Width and height in world units (scaled by the entity's scale).
    pub size: [f32; 2],
    /// Keeps its size on screen: `size` is how big it looks from one unit away (Godot's
    /// `fixed_size`; an orthographic camera already keeps it).
    pub fixed_size: bool,
    /// The point of the quad on the entity's origin: (0, 0) bottom left, (1, 1) top right.
    pub pivot: [f32; 2],
    /// Moves the quad in its own plane, in world units (x right, y up).
    pub offset: [f32; 2],
    /// How it turns toward the camera.
    pub facing: Facing,
    /// Linear colour multiplied into the base colour.
    #[reflect(widget = "color")]
    pub tint: [f32; 4],
    /// The sprite material's blending.
    pub alpha_mode: AlphaMode,
    /// The sprite material is lit (else unlit).
    pub shaded: bool,
    /// The sprite material draws both faces.
    pub double_sided: bool,
    /// Hidden behind nearer surfaces (off: drawn over them; Godot's `no_depth_test`).
    pub depth_test: bool,
    /// Rendered into shadow maps (facing the camera there too).
    pub cast_shadows: bool,
    /// How the image is filtered (M21 21.81; Unreal's texture Filter, Godot's `texture_filter`).
    #[serde(skip_serializing_if = "TextureFilter::is_default")]
    pub filter: TextureFilter,
}

impl Default for Billboard {
    fn default() -> Self {
        Self {
            material: None,
            texture: None,
            region: None,
            size: [1.0, 1.0],
            fixed_size: false,
            pivot: [0.5, 0.5],
            offset: [0.0, 0.0],
            facing: Facing::Camera,
            tint: [1.0; 4],
            alpha_mode: AlphaMode::Blend,
            shaded: false,
            double_sided: true,
            depth_test: true,
            cast_shadows: false,
            filter: TextureFilter::Default,
        }
    }
}

impl Billboard {
    /// Refuses values out of range, naming the field.
    pub fn validate(&self) -> Result<(), String> {
        positive("Billboard.size", &self.size)?;
        within("Billboard.pivot", &self.pivot, -MAX_EXTENT, MAX_EXTENT)?;
        within("Billboard.offset", &self.offset, -MAX_EXTENT, MAX_EXTENT)?;
        within("Billboard.tint", &self.tint, 0.0, f32::MAX)?;
        if let Some(region) = &self.region {
            check_region(region)?;
        }
        check_alpha("Billboard.alpha_mode", self.alpha_mode)
    }
}

/// World-space text shaped and rasterized by the UI (its fonts and glyph atlas).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Rendering", default, validate = Self::validate)]
#[serde(default, deny_unknown_fields)]
pub struct TextRender {
    /// The text (lines split at `\n`).
    pub text: String,
    /// The em height in world units (Godot's `font_size` × `pixel_size`).
    #[reflect(range(min = 0.0001, max = 10000.0))]
    pub size: f32,
    /// Glyphs are rasterized at this many pixels per em (Godot's `font_size`).
    #[reflect(range(min = 1.0, max = 256.0))]
    pub resolution: f32,
    /// Linear colour.
    #[reflect(widget = "color")]
    pub color: [f32; 4],
    /// Where the lines sit across the origin (the block is centred vertically).
    pub align: HorizontalAlign,
    /// How it turns toward the camera.
    pub facing: Facing,
    /// Keeps its size on screen (as [`Billboard::fixed_size`]).
    pub fixed_size: bool,
    /// Moves the text in its own plane, in world units (x right, y up).
    pub offset: [f32; 2],
    /// Blending (`Mask` cuts glyph edges at its cutoff).
    pub alpha_mode: AlphaMode,
    /// Lit (else unlit).
    pub shaded: bool,
    /// Both faces drawn.
    pub double_sided: bool,
    /// Hidden behind nearer surfaces (off: drawn over them).
    pub depth_test: bool,
    /// Rendered into shadow maps.
    pub cast_shadows: bool,
    /// An outline around each glyph, drawn behind the text (M21 21.40; Godot's `outline_size`
    /// and `outline_modulate`, Unreal's font outline).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline: Option<TextOutline3d>,
}

/// The largest 3D text outline, in raster pixels.
pub const MAX_TEXT_OUTLINE_PX: f32 = 64.0;

/// A 3D text's outline: how far it reaches from each glyph's edge and its colour.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct TextOutline3d {
    /// Its reach in raster pixels (at the text's `resolution`).
    #[reflect(range(min = 0.0, max = 64.0))]
    pub width: f32,
    /// Linear colour.
    #[reflect(widget = "color")]
    pub color: [f32; 4],
}

impl Default for TextRender {
    fn default() -> Self {
        Self {
            text: String::new(),
            size: 0.16,
            resolution: 32.0,
            color: [1.0; 4],
            align: HorizontalAlign::Center,
            facing: Facing::Camera,
            fixed_size: false,
            offset: [0.0, 0.0],
            alpha_mode: AlphaMode::Blend,
            shaded: false,
            double_sided: true,
            depth_test: true,
            cast_shadows: false,
            outline: None,
        }
    }
}

impl TextRender {
    /// Refuses values out of range, naming the field.
    pub fn validate(&self) -> Result<(), String> {
        if self.text.len() > MAX_TEXT_BYTES {
            return Err(format!(
                "TextRender.text is {} bytes; at most {MAX_TEXT_BYTES}",
                self.text.len()
            ));
        }
        positive("TextRender.size", &[self.size])?;
        within("TextRender.resolution", &[self.resolution], 1.0, 256.0)?;
        within("TextRender.color", &self.color, 0.0, f32::MAX)?;
        within("TextRender.offset", &self.offset, -MAX_EXTENT, MAX_EXTENT)?;
        if let Some(outline) = &self.outline {
            within(
                "TextRender.outline.width",
                &[outline.width],
                0.0,
                MAX_TEXT_OUTLINE_PX,
            )?;
            within("TextRender.outline.color", &outline.color, 0.0, f32::MAX)?;
        }
        check_alpha("TextRender.alpha_mode", self.alpha_mode)
    }
}

/// Every value finite and in `lo..=hi`.
fn within(field: &str, values: &[f32], lo: f32, hi: f32) -> Result<(), String> {
    match values
        .iter()
        .all(|v| v.is_finite() && (lo..=hi).contains(v))
    {
        true => Ok(()),
        false => Err(format!("{field} {values:?} must be finite, in {lo}..={hi}")),
    }
}

/// Every value finite, above zero and at most [`MAX_EXTENT`].
fn positive(field: &str, values: &[f32]) -> Result<(), String> {
    match values
        .iter()
        .all(|v| v.is_finite() && *v > 0.0 && *v <= MAX_EXTENT)
    {
        true => Ok(()),
        false => Err(format!(
            "{field} {values:?} must be above 0, at most {MAX_EXTENT}"
        )),
    }
}

/// A region inside 0..1 with a positive width and height.
fn check_region(region: &[f32; 4]) -> Result<(), String> {
    within("Billboard.region", region, 0.0, 1.0)?;
    let [u, v, w, h] = *region;
    match w > 0.0 && h > 0.0 && u + w <= 1.0 + 1e-6 && v + h <= 1.0 + 1e-6 {
        true => Ok(()),
        false => Err(format!(
            "Billboard.region {region:?} must have a positive size inside the texture"
        )),
    }
}

/// A mask cutoff in 0..=1.
fn check_alpha(field: &str, mode: AlphaMode) -> Result<(), String> {
    match mode {
        AlphaMode::Mask { cutoff } => within(&format!("{field}.cutoff"), &[cutoff], 0.0, 1.0),
        _ => Ok(()),
    }
}
