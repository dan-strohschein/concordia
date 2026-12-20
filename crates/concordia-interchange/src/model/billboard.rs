//! Camera-facing sprites and world text (since 1.23; M21 21.19): Godot's `Sprite3D` and
//! `Label3D`, Unreal's Billboard and Text Render components.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::material::{IxAlphaMode, IxTextureFilter};
use crate::id::IxId;

/// How a sprite or text turns toward the camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum IxFacing {
    /// Fixed in the world, facing the node's +Z.
    #[default]
    Fixed,
    /// Parallel to the view plane.
    Camera,
    /// Upright, turning about Y only.
    AxisY,
}

/// How a sprite or text is drawn: facing, sizing and surface state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct IxSpriteDraw {
    /// How it turns toward the camera.
    pub facing: IxFacing,
    /// Keeps its size on screen (sized as seen from one unit away).
    pub fixed_size: bool,
    /// Moves it in its own plane, in document units (x right, y up).
    pub offset: [f64; 2],
    /// Linear RGBA multiplied into its colour.
    pub color: [f32; 4],
    /// Blending.
    pub alpha: IxAlphaMode,
    /// Lit (else unlit).
    pub shaded: bool,
    /// Both faces drawn.
    pub double_sided: bool,
    /// Hidden behind nearer surfaces.
    pub depth_test: bool,
    /// Casts shadows.
    pub cast_shadows: bool,
}

impl Default for IxSpriteDraw {
    fn default() -> Self {
        Self {
            facing: IxFacing::Fixed,
            fixed_size: false,
            offset: [0.0; 2],
            color: [1.0; 4],
            alpha: IxAlphaMode::Blend,
            shaded: false,
            double_sided: true,
            depth_test: true,
            cast_shadows: false,
        }
    }
}

/// A textured quad.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxBillboard {
    /// The image asset drawn (none: a plain quad of `draw.color`).
    #[serde(default)]
    pub texture: Option<IxId>,
    /// The part of the image shown: u, v, width, height in UV units (none: all of it).
    #[serde(default)]
    pub region: Option<[f32; 4]>,
    /// Width and height in document units.
    pub size: [f64; 2],
    /// The quad point on the node's origin: (0, 0) bottom left, (1, 1) top right.
    #[serde(default = "centre")]
    pub pivot: [f32; 2],
    /// Facing, sizing and surface state.
    #[serde(default)]
    pub draw: IxSpriteDraw,
    /// How the image is filtered (since 1.56).
    #[serde(default, skip_serializing_if = "IxTextureFilter::is_default")]
    pub filter: IxTextureFilter,
}

/// How 3D text lines sit across the origin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum IxTextAlign {
    /// Lines start at the origin.
    Left,
    /// Lines are centred on it.
    #[default]
    Center,
    /// Lines end at it.
    Right,
}

/// World-space text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxText3d {
    /// The text.
    pub text: String,
    /// The em height in document units.
    pub size: f64,
    /// Pixels per em the glyphs are rasterized at.
    #[serde(default = "resolution")]
    pub resolution: f32,
    /// Line alignment.
    #[serde(default)]
    pub align: IxTextAlign,
    /// Facing, sizing and surface state.
    #[serde(default)]
    pub draw: IxSpriteDraw,
    /// An outline around each glyph, its reach in raster pixels (since 1.33).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<crate::model::ui::IxTextOutline>,
}

fn centre() -> [f32; 2] {
    [0.5, 0.5]
}

fn resolution() -> f32 {
    32.0
}
