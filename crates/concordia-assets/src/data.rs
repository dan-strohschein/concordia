//! Derived data stored in the DDC (postcard-encoded) and consumed by the renderer.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::AssetRef;
use crate::error::AssetError;

/// Pixel format of imported textures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum TextureFormat {
    /// 8-bit RGBA, sRGB-encoded (color).
    Rgba8Srgb,
    /// 8-bit RGBA, linear (normals, masks).
    Rgba8Linear,
    /// 16-bit float RGBA (HDR).
    Rgba16Float,
    /// One 8-bit linear channel (coverage masks, e.g. glyph atlases).
    R8,
}

impl TextureFormat {
    /// Bytes per pixel.
    pub fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Rgba8Srgb | Self::Rgba8Linear => 4,
            Self::Rgba16Float => 8,
            Self::R8 => 1,
        }
    }

    /// Appends straight-alpha linear colour `c` as one texel (clamped; sRGB colour encoded, R8
    /// keeps red), as a GPU writes it.
    pub fn push_linear(self, pixels: &mut Vec<u8>, c: [f32; 4]) {
        let unorm = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        match self {
            Self::Rgba16Float => {
                for v in c {
                    pixels.extend(half::f16::from_f32(v).to_le_bytes());
                }
            }
            Self::Rgba8Srgb => {
                pixels.extend([c[0], c[1], c[2]].map(|v| unorm(srgb_encode(v))));
                pixels.push(unorm(c[3]));
            }
            Self::Rgba8Linear => pixels.extend(c.map(unorm)),
            Self::R8 => pixels.push(unorm(c[0])),
        }
    }
}

/// A 2D texture with its mip chain (mip 0 first, tightly packed rows).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TextureData {
    /// Width of mip 0.
    pub width: u32,
    /// Height of mip 0.
    pub height: u32,
    /// Pixel format.
    pub format: TextureFormat,
    /// Mip levels.
    pub mips: Vec<Vec<u8>>,
}

impl TextureData {
    /// Mip 0 as linear RGBA, rows from the top, as the GPU samples it (sRGB color decoded, alpha
    /// linear; R8 reads as (r, 0, 0, 1)).
    pub fn linear_rgba(&self) -> Result<Vec<[f32; 4]>, String> {
        let bytes = self.mips.first().ok_or("texture has no mips")?;
        let expected = self.width as usize * self.height as usize * self.format.bytes_per_pixel();
        if bytes.len() != expected {
            return Err(format!(
                "{}×{} {:?} needs {expected} bytes, got {}",
                self.width,
                self.height,
                self.format,
                bytes.len()
            ));
        }
        let unorm = |c: u8| f32::from(c) / 255.0;
        Ok(match self.format {
            TextureFormat::Rgba16Float => bytes
                .as_chunks::<8>()
                .0
                .iter()
                .map(|p| [0, 2, 4, 6].map(|i| half::f16::from_le_bytes([p[i], p[i + 1]]).to_f32()))
                .collect(),
            TextureFormat::Rgba8Linear => bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| p.map(unorm))
                .collect(),
            TextureFormat::Rgba8Srgb => bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| {
                    let [r, g, b] = [p[0], p[1], p[2]].map(srgb_to_linear);
                    [r, g, b, unorm(p[3])]
                })
                .collect(),
            TextureFormat::R8 => bytes.iter().map(|&r| [unorm(r), 0.0, 0.0, 1.0]).collect(),
        })
    }

    /// Mip 0 as linear RGB, rows from the top (alpha dropped; sRGB decoded).
    pub fn linear_rgb(&self) -> Result<Vec<[f32; 3]>, String> {
        if self.format == TextureFormat::R8 {
            return Err("a one-channel texture isn't color".into());
        }
        Ok(self
            .linear_rgba()?
            .into_iter()
            .map(|[r, g, b, _]| [r, g, b])
            .collect())
    }
}

/// An 8-bit sRGB-encoded value as linear.
pub fn srgb_to_linear(c: u8) -> f32 {
    let x = f32::from(c) / 255.0;
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

/// The sRGB transfer function (linear → encoded), as the GPU applies when writing sRGB targets.
pub fn srgb_encode(linear: f32) -> f32 {
    let x = linear.clamp(0.0, 1.0);
    if x <= 0.003_130_8 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

/// A triangle mesh as de-interleaved streams (pulled from bindless buffers by shaders).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
pub struct MeshData {
    /// Positions.
    pub positions: Vec<[f32; 3]>,
    /// Unit normals.
    pub normals: Vec<[f32; 3]>,
    /// Tangents (xyz) with bitangent sign (w).
    pub tangents: Vec<[f32; 4]>,
    /// First UV set.
    pub uv0: Vec<[f32; 2]>,
    /// Second UV set (optional).
    pub uv1: Vec<[f32; 2]>,
    /// Vertex colors (optional).
    pub colors: Vec<[f32; 4]>,
    /// Skin joint indices (optional).
    pub joints: Vec<[u16; 4]>,
    /// Skin weights (optional).
    pub weights: Vec<[f32; 4]>,
    /// Triangle list indices.
    pub indices: Vec<u32>,
    /// Axis-aligned bounds (min, max).
    pub aabb: ([f32; 3], [f32; 3]),
    /// Meshlets for virtualized geometry (empty until M4).
    pub meshlets: Vec<u8>,
    /// Coarser levels of detail, finest first (M21 21.89, ADR-0525): each a triangle list over the
    /// same vertices with its object-space error. Empty: the mesh draws in full at any distance.
    pub lods: Vec<MeshLod>,
    /// Custom vertex data, four floats a vertex (Godot's `ARRAY_CUSTOM0`, Unreal's extra UV
    /// channels; M21 21.50), or empty. Run-time meshes only: import artifacts don't carry it.
    #[serde(skip)]
    pub custom0: Vec<[f32; 4]>,
    /// Custom streams 1–3 (`ARRAY_CUSTOM1`–`3`, `CUSTOM1`–`3`; M21 21.56), as `custom0`.
    #[serde(skip)]
    pub custom1: Vec<[f32; 4]>,
    /// The third custom stream.
    #[serde(skip)]
    pub custom2: Vec<[f32; 4]>,
    /// The fourth custom stream.
    #[serde(skip)]
    pub custom3: Vec<[f32; 4]>,
}

/// One coarser level of a mesh: its triangles and how far its surface strays from the full mesh.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
pub struct MeshLod {
    /// Triangle list indices into the mesh's vertices.
    pub indices: Vec<u32>,
    /// The most its surface strays from the full mesh, in object-space units (metres).
    pub error: f32,
}

impl MeshData {
    /// The four custom streams, `custom0` first.
    pub fn customs(&self) -> [&Vec<[f32; 4]>; 4] {
        [&self.custom0, &self.custom1, &self.custom2, &self.custom3]
    }

    /// Checks stream lengths and index range.
    pub fn validate(&self) -> Result<(), AssetError> {
        let n = self.positions.len();
        let bad = |what: &str| Err(AssetError::Decode(format!("mesh: {what}")));
        if n == 0 || self.indices.is_empty() || !self.indices.len().is_multiple_of(3) {
            return bad("needs vertices and a whole number of triangles");
        }
        for (name, len) in [
            ("normals", self.normals.len()),
            ("tangents", self.tangents.len()),
            ("uv0", self.uv0.len()),
        ] {
            if len != n {
                return bad(&format!("{name} has {len} entries for {n} positions"));
            }
        }
        for (name, len) in [
            ("uv1", self.uv1.len()),
            ("colors", self.colors.len()),
            ("joints", self.joints.len()),
            ("weights", self.weights.len()),
            ("custom0", self.custom0.len()),
            ("custom1", self.custom1.len()),
            ("custom2", self.custom2.len()),
            ("custom3", self.custom3.len()),
        ] {
            if len != 0 && len != n {
                return bad(&format!("{name} has {len} entries for {n} positions"));
            }
        }
        if !self.indices.iter().all(|i| (*i as usize) < n) {
            return bad("index out of range");
        }
        self.validate_lods()
    }

    /// Checks each level: whole triangles in range, a finite error that never falls.
    fn validate_lods(&self) -> Result<(), AssetError> {
        let n = self.positions.len();
        let mut last = 0.0f32;
        for (k, lod) in self.lods.iter().enumerate() {
            let fault = if lod.indices.is_empty() || !lod.indices.len().is_multiple_of(3) {
                "needs a whole number of triangles"
            } else if lod.indices.iter().any(|i| (*i as usize) >= n) {
                "index out of range"
            } else if !lod.error.is_finite() || lod.error < last {
                "error must be finite and no less than the level before"
            } else {
                last = lod.error;
                continue;
            };
            return Err(AssetError::Decode(format!("mesh: lod {}: {fault}", k + 1)));
        }
        Ok(())
    }

    /// Bounds of the positions.
    pub fn compute_aabb(positions: &[[f32; 3]]) -> ([f32; 3], [f32; 3]) {
        positions
            .iter()
            .fold(([f32::MAX; 3], [f32::MIN; 3]), |(lo, hi), p| {
                (
                    std::array::from_fn(|i| lo[i].min(p[i])),
                    std::array::from_fn(|i| hi[i].max(p[i])),
                )
            })
    }
}

/// How alpha is used: the blend mode.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
pub enum AlphaMode {
    /// Fully opaque.
    #[default]
    Opaque,
    /// Alpha-tested at a cutoff.
    Mask {
        /// Cutoff (glTF default 0.5).
        #[reflect(range(min = 0.0, max = 1.0))]
        cutoff: f32,
    },
    /// Alpha-blended (sorted back to front).
    Blend,
    /// Added to what is behind, scaled by alpha; casts no shadow.
    Additive,
    /// Premultiplied-alpha over: the colour is added as it is, alpha dims what is behind.
    Premultiplied,
    /// Multiplies what is behind by `lerp(1, unlit colour, alpha)`; casts no shadow.
    Modulate,
}

impl AlphaMode {
    /// Drawn after the opaque surfaces, back to front, blended over them.
    #[inline]
    pub fn is_translucent(self) -> bool {
        matches!(
            self,
            Self::Blend | Self::Additive | Self::Premultiplied | Self::Modulate
        )
    }

    /// Whether shading is scaled by alpha before blending (premultiplied by the program).
    pub fn scales_by_alpha(self) -> bool {
        matches!(self, Self::Blend | Self::Additive)
    }

    /// Whether decals project onto it (opaque and masked surfaces; Unreal's decals skip
    /// translucent ones; M21 21.18).
    pub fn takes_decals(self) -> bool {
        matches!(self, Self::Opaque | Self::Mask { .. })
    }

    /// Whether it casts shadows (additive and modulating surfaces block no light).
    pub fn casts_shadow(self) -> bool {
        !matches!(self, Self::Additive | Self::Modulate)
    }
}

/// Which faces of a material are culled.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    Serialize,
    Deserialize,
    Reflect,
)]
pub enum FaceCull {
    /// Back faces (counter-clockwise is front).
    #[default]
    Back,
    /// Front faces.
    Front,
    /// None: both faces are drawn.
    Disabled,
}

impl FaceCull {
    /// M1 and glTF's `double_sided`: both faces, else back faces culled.
    pub fn from_double_sided(double_sided: bool) -> Self {
        match double_sided {
            true => Self::Disabled,
            false => Self::Back,
        }
    }
}

/// Whether a material writes depth.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    Serialize,
    Deserialize,
    Reflect,
)]
pub enum DepthWrite {
    /// By the alpha mode: opaque and masked surfaces write, translucent ones don't.
    #[default]
    Auto,
    /// Always.
    On,
    /// Never.
    Off,
    /// A translucent surface's pixels at least [`PREPASS_ALPHA`] opaque write depth in a pass of
    /// their own just before it blends, so it sorts against itself (M21 21.50; Unreal's
    /// translucent "Output Depth and Velocity", Godot's `depth_prepass_alpha`); the blended
    /// draw writes none. An opaque or masked surface writes as `Auto`.
    Prepass,
}

/// How opaque a translucent pixel must be to write depth in its material's pre-pass
/// ([`DepthWrite::Prepass`]).
pub const PREPASS_ALPHA: f32 = 0.99;

/// Draws an imported or built-in mesh with a material (read by the renderer).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Rendering", default)]
#[serde(deny_unknown_fields)]
pub struct MeshRenderer {
    /// The mesh.
    pub mesh: AssetRef,
    /// The material.
    pub material: AssetRef,
    /// Casts shadows.
    #[serde(default = "yes")]
    pub cast_shadows: bool,
    /// Whether it moves, as a hint for the shadow cache (M4 4.7b); `Auto` watches it move.
    #[serde(default)]
    pub mobility: Mobility,
}

/// Draws rigid pieces of shared meshes (a broken breakable's parts, M8 8.5b): each vertex's
/// first joint is its piece, and only the pieces in `shown` appear.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Rendering", default)]
#[serde(deny_unknown_fields)]
pub struct PieceRenderer {
    /// The meshes, each with its material (a breakable's surface and interior).
    pub meshes: Vec<MeshRenderer>,
    /// How many pieces the meshes hold.
    pub pieces: u32,
    /// The pieces drawn, ascending.
    pub shown: Vec<u32>,
    /// The breakable whose single palette this part joins (8.5c); none: a palette of its own.
    #[serde(default)]
    pub group: Option<concordia_core::id::EntityId>,
}

/// How a mesh moves, a hint for virtual shadow maps' cache (M4 4.7b). A wrong hint never
/// changes the picture, only the cost.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum Mobility {
    /// Dynamic while it has moved in the last 60 frames, static otherwise.
    #[default]
    Auto,
    /// Kept in the static pages even when it moves (each move redraws them): for things that
    /// move once.
    Static,
    /// Drawn into the dynamic pages from its first frame: doors, platforms, projectiles.
    Movable,
}

fn yes() -> bool {
    true
}

impl Default for MeshRenderer {
    /// The built-in cube with the default material.
    fn default() -> Self {
        let builtin = |kind: &str, name: &str| AssetRef::Builtin {
            kind: kind.to_owned(),
            name: name.to_owned(),
        };
        Self {
            mesh: builtin("mesh", "cube"),
            material: builtin("material", "default"),
            cast_shadows: true,
            mobility: Mobility::Auto,
        }
    }
}

/// Deforms this entity's `MeshRenderer` mesh with a skin (`asset:<id>#skin/<index>`); its bones are found by name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Animation")]
#[serde(deny_unknown_fields)]
pub struct Skinned {
    /// The skin sub-asset.
    pub skin: AssetRef,
}

/// A skin: joints (prefab entity ids) and inverse bind matrices (column-major).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SkinData {
    /// Joint names in joint-index order.
    pub joint_names: Vec<String>,
    /// Joint entity ids in the prefab, in joint-index order.
    pub joints: Vec<concordia_core::id::EntityId>,
    /// Inverse bind matrices, one per joint.
    pub inverse_bind: Vec<[f32; 16]>,
}

/// What an animation channel drives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum ChannelPath {
    /// Translation (vec3).
    Translation,
    /// Rotation (quat xyzw).
    Rotation,
    /// Scale (vec3).
    Scale,
    /// Morph target weights.
    Weights,
}

/// How keyframes are interpolated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum Interpolation {
    /// Linear (slerp for rotations).
    Linear,
    /// Hold the previous key.
    Step,
    /// Cubic spline (values hold in-tangent, value, out-tangent).
    CubicSpline,
}

/// One animated property of one node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Channel {
    /// Target entity id in the prefab.
    pub target: concordia_core::id::EntityId,
    /// The target node's name (bone names bind clips to other skeletons).
    pub target_name: String,
    /// Property.
    pub path: ChannelPath,
    /// Interpolation.
    pub interpolation: Interpolation,
    /// Key times in seconds.
    pub times: Vec<f32>,
    /// Flattened key values.
    pub values: Vec<f32>,
}

/// An animation clip (played from M2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ClipData {
    /// Clip name.
    pub name: String,
    /// Length in seconds.
    pub duration: f32,
    /// Keys per second as authored (FBX); `None` when the format has none (glTF).
    pub frame_rate: Option<f32>,
    /// Channels.
    pub channels: Vec<Channel>,
    /// Named moments (footsteps, hits), sorted by time; from the import settings (2.4.4).
    pub events: Vec<ClipEvent>,
    /// Keys on reflected fields of the animated entity and those below it (M21 21.20).
    #[serde(default)]
    pub properties: Vec<crate::PropertyTrack>,
}

/// Where a clip's notifies sit in the editor's notify tracks (ADR-0421); cosmetic, playback
/// ignores it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct NotifyLayout {
    /// Track names, top to bottom.
    pub tracks: Vec<String>,
    /// Each event's track per firing, parallel to the event's firings (missing: the first track).
    pub placed: std::collections::BTreeMap<String, Vec<String>>,
}

impl NotifyLayout {
    /// Whether it says nothing (no tracks, nothing placed).
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty() && self.placed.is_empty()
    }
}

/// A named moment in a clip, raised as a signal when playback crosses it (M2 phase 2.4.4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ClipEvent {
    /// Seconds from the clip's start (0..=duration).
    pub time: f32,
    /// What happens (gameplay matches on it).
    pub name: String,
}

/// Checks a clip's events: finite times within `0..=duration`, in order, with non-empty names.
pub fn validate_events(clip: &ClipData) -> Result<(), String> {
    for (i, e) in clip.events.iter().enumerate() {
        if e.name.is_empty() {
            return Err(format!("event {i} (at {} s) has an empty name", e.time));
        }
        if !(e.time.is_finite() && (0.0..=clip.duration).contains(&e.time)) {
            return Err(format!(
                "event {:?} at {} s is outside the clip (0..={} s)",
                e.name, e.time, clip.duration
            ));
        }
    }
    if let Some(w) = clip.events.windows(2).find(|w| w[1].time < w[0].time) {
        return Err(format!(
            "events are out of order: {:?} at {} s comes after {:?} at {} s",
            w[1].name, w[1].time, w[0].name, w[0].time
        ));
    }
    Ok(())
}

/// A punctual light from an imported file (turned into light components when rendering arrives).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum LightData {
    /// Directional light (illuminance in lux).
    Directional {
        /// Linear color.
        color: [f32; 3],
        /// Lux.
        intensity: f32,
    },
    /// Point light (candela).
    Point {
        /// Linear color.
        color: [f32; 3],
        /// Candela.
        intensity: f32,
        /// Range (None = infinite).
        range: Option<f32>,
    },
    /// Spot light (candela).
    Spot {
        /// Linear color.
        color: [f32; 3],
        /// Candela.
        intensity: f32,
        /// Range (None = infinite).
        range: Option<f32>,
        /// Inner cone angle (radians).
        inner: f32,
        /// Outer cone angle (radians).
        outer: f32,
    },
}

/// A camera from an imported file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum CameraData {
    /// Perspective (vertical fov in radians).
    Perspective {
        /// Vertical field of view.
        yfov: f32,
        /// Near plane.
        znear: f32,
        /// Far plane (None = infinite).
        zfar: Option<f32>,
    },
    /// Orthographic.
    Orthographic {
        /// Half width.
        xmag: f32,
        /// Half height.
        ymag: f32,
        /// Near plane.
        znear: f32,
        /// Far plane.
        zfar: f32,
    },
}
