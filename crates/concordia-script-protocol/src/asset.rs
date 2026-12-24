//! Asset commands (M21 21.9, ADR-0440): meshes, material instances and textures a script makes
//! at run time. A run names what it creates before anything applies
//! ([`TransientId::scripted`]); the commands apply in plan order after the run, to the play
//! world's transient assets. [`AssetOp::check`] is the structural check both the guest SDK (so
//! errors reach the guest's code) and the host (which trusts no guest) run.

use concordia_core::id::EntityId;
use concordia_core::transient::{TransientId, TransientKind};
use serde::{Deserialize, Serialize};

/// The widest and tallest texture a script may make (the transient registry's limit).
pub const MAX_TEXTURE_SIZE: u32 = 16384;

/// The widest and tallest render target a material draws into (M21 21.57: GPU-drawn; 2048² at
/// RGBA8 is 16 MiB a target).
pub const MAX_RENDER_TARGET_SIZE: u32 = 4096;

/// A triangle mesh's vertex streams and indices. Empty normals are computed from the
/// triangles and empty tangents by MikkTSpace; empty UVs and colours are left out (or filled
/// with defaults).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MeshArrays {
    /// Positions.
    pub positions: Vec<[f32; 3]>,
    /// Unit normals (empty: computed).
    pub normals: Vec<[f32; 3]>,
    /// Tangents (xyz) with bitangent sign (w) (empty: MikkTSpace from the UVs).
    pub tangents: Vec<[f32; 4]>,
    /// First UV set, or empty.
    pub uv0: Vec<[f32; 2]>,
    /// Second UV set, or empty.
    pub uv1: Vec<[f32; 2]>,
    /// Linear vertex colours, or empty.
    pub colors: Vec<[f32; 4]>,
    /// Triangle-list indices.
    pub indices: Vec<u32>,
    /// Custom vertex data, four floats a vertex (Godot's `ARRAY_CUSTOM0`, read as `CUSTOM0`;
    /// Unreal's extra UV channels, `TexCoord[2..3]`), or empty (M21 21.50).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom0: Vec<[f32; 4]>,
    /// The second custom stream (`ARRAY_CUSTOM1`, `CUSTOM1`; M21 21.56), or empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom1: Vec<[f32; 4]>,
    /// The third custom stream (`ARRAY_CUSTOM2`, `CUSTOM2`), or empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom2: Vec<[f32; 4]>,
    /// The fourth custom stream (`ARRAY_CUSTOM3`, `CUSTOM3`), or empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom3: Vec<[f32; 4]>,
    /// Skin joint indices, four a vertex (an imported skinned mesh's, in its skin's bind order;
    /// Unreal's `FSkinWeightVertexBuffer`), or empty. Read only: script meshes aren't skinned.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub joints: Vec<[u16; 4]>,
    /// Skin weights, four a vertex, beside `joints`, or empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub weights: Vec<[f32; 4]>,
}

/// Flat `values` as `N`-float items (a mesh stream crossing the WIT boundary), named `name` in
/// errors.
pub fn mesh_items<T: Copy, const N: usize>(
    values: Vec<T>,
    name: &str,
) -> Result<Vec<[T; N]>, String> {
    let (items, rest) = values.as_chunks::<N>();
    match rest.is_empty() {
        true => Ok(items.to_vec()),
        false => Err(format!(
            "mesh {name}: {} values, not a whole number of {N}-value items",
            values.len()
        )),
    }
}

/// New values for part of a mesh: the given streams from `first_vertex`, indices from
/// `first_index`. Empty streams are left alone.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MeshPatch {
    /// The first vertex the streams replace.
    pub first_vertex: u32,
    /// Positions.
    pub positions: Vec<[f32; 3]>,
    /// Normals.
    pub normals: Vec<[f32; 3]>,
    /// Tangents.
    pub tangents: Vec<[f32; 4]>,
    /// First UV set.
    pub uv0: Vec<[f32; 2]>,
    /// Second UV set.
    pub uv1: Vec<[f32; 2]>,
    /// Vertex colours.
    pub colors: Vec<[f32; 4]>,
    /// The first index `indices` replaces.
    pub first_index: u32,
    /// Indices.
    pub indices: Vec<u32>,
}

/// A material parameter's new value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ParamValue {
    /// A number (`surface.roughness`).
    Scalar(f32),
    /// 1 to 4 numbers: a vector or a linear colour (`surface.base_color`).
    Vector(Vec<f32>),
    /// A texture reference (`asset:…`, `builtin:…` or `transient:texture/…`).
    Texture(String),
    /// Any other field value, as JSON (`alpha_mode`: `"Blend"`).
    Json(String),
    /// Drops the override (the parent's value applies again).
    Clear,
}

/// One parameter override: `<node>.<field>` or a material field (`alpha_mode`, `cull`,
/// `depth_test`, `depth_write`, `unlit`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Param {
    /// The parameter.
    pub name: String,
    /// Its value.
    pub value: ParamValue,
}

/// A texture's texel format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PixelFormat {
    /// 8-bit RGBA, sRGB-encoded (colour).
    Rgba8Srgb,
    /// 8-bit RGBA, linear.
    Rgba8Linear,
    /// 16-bit float RGBA (HDR).
    Rgba16Float,
    /// One 8-bit linear channel.
    R8,
}

impl PixelFormat {
    /// Bytes per texel.
    pub fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Rgba8Srgb | Self::Rgba8Linear => 4,
            Self::Rgba16Float => 8,
            Self::R8 => 1,
        }
    }

    /// Whether a render target may have this format (M21 21.62; Unreal's `RTF_RGBA8_SRGB`,
    /// `RTF_RGBA8` and `RTF_RGBA16f`): the RGBA ones.
    pub fn is_render_target(self) -> bool {
        self != Self::R8
    }
}

/// A single-mip texture: rows from the top, tightly packed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextureImage {
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
    /// Texel format.
    pub format: PixelFormat,
    /// Texels.
    pub bytes: Vec<u8>,
}

/// New texels for a rectangle of a texture, in its format.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TexturePatch {
    /// Left column.
    pub x: u32,
    /// Top row.
    pub y: u32,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
    /// Texels, rows from the top.
    pub bytes: Vec<u8>,
}

/// Where a stamp lands in a render target (M21 21.111; the position and size of Unreal's
/// `UCanvas::K2_DrawMaterial`), in texels: its top-left may lie outside the target, which clips it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StampRect {
    /// Left column (may be negative).
    pub x: i32,
    /// Top row (may be negative).
    pub y: i32,
    /// Width, 1..=[`MAX_RENDER_TARGET_SIZE`].
    pub width: u32,
    /// Height, 1..=[`MAX_RENDER_TARGET_SIZE`].
    pub height: u32,
}

impl StampRect {
    /// Refuses an empty or over-large stamp.
    pub fn check(&self) -> Result<(), String> {
        let sides = [self.width, self.height];
        match sides.iter().any(|s| *s == 0 || *s > MAX_RENDER_TARGET_SIZE) {
            true => Err(format!(
                "a stamp is 1..={MAX_RENDER_TARGET_SIZE} texels a side, got {}×{}",
                self.width, self.height
            )),
            false => Ok(()),
        }
    }

    /// The texels of a `size` target it covers, as (x, y, width, height); `None` when it misses.
    pub fn clipped(&self, size: [u32; 2]) -> Option<[u32; 4]> {
        let span = |at: i32, len: u32, max: u32| {
            let start = i64::from(at).clamp(0, i64::from(max));
            let end = (i64::from(at) + i64::from(len)).clamp(0, i64::from(max));
            (end > start).then(|| (start as u32, (end - start) as u32))
        };
        let (x, w) = span(self.x, self.width, size[0])?;
        let (y, h) = span(self.y, self.height, size[1])?;
        Some([x, y, w, h])
    }
}

/// One change to the play world's transient assets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AssetOp {
    /// Make a mesh.
    CreateMesh(MeshArrays),
    /// Replace a mesh whole.
    ReplaceMesh(TransientId, MeshArrays),
    /// Replace part of a mesh.
    PatchMesh(TransientId, MeshPatch),
    /// Make a material instance of `parent` (a material asset, built-in or transient material).
    CreateMaterial {
        /// The parent material's reference.
        parent: String,
        /// Overrides.
        params: Vec<Param>,
    },
    /// Change a material instance's overrides.
    SetParams(TransientId, Vec<Param>),
    /// Make a texture.
    CreateTexture(TextureImage),
    /// Make a texture array from layers of one size and format, packed with a mip chain (M21
    /// 21.44; [`array::TextureArray`]); the host packs it and makes the mips.
    CreateTextureArray(Vec<TextureImage>),
    /// Build a particle effect from its description (M21 21.50): `.vfx.ron` text, the effect
    /// file format (emitters, their module stacks and arguments, user parameters). The host
    /// checks it as the effect importer does; spawn it with a `VfxEffect` naming the new
    /// `transient:effect/…` and set its user parameters (Niagara's `SpawnSystemAtLocation` and
    /// `SetVariable*`).
    CreateEffect(String),
    /// Write a rectangle of a texture.
    PatchTexture(TransientId, TexturePatch),
    /// Release an asset.
    Release(TransientId),
    /// Draw a `Ui`-domain material over the whole of a texture, replacing its texels (M21
    /// 21.49; Unreal's `UKismetRenderingLibrary::DrawMaterialToRenderTarget`): the material's
    /// `input.uv0` spans the texture and `ui.size` is its size; it may sample other textures,
    /// another render target included (ping-pong).
    DrawMaterial {
        /// The texture drawn into (a transient texture: a render target).
        target: TransientId,
        /// The material's reference.
        material: String,
    },
    /// Stamp a `Ui`-domain material into a rectangle of a render target, blended over the texels
    /// already there (alpha over), keeping the rest (M21 21.111, ADR-0546; Unreal's
    /// `BeginDrawCanvasToRenderTarget` and `UCanvas::K2_DrawMaterial` with a translucent
    /// material): the material's `input.uv0` spans the stamp and `ui.size` is its size.
    StampMaterial {
        /// The texture stamped into (a transient texture: a render target).
        target: TransientId,
        /// The material's reference.
        material: String,
        /// Where it lands.
        at: StampRect,
    },
    /// Edit an entity's `InstancedMesh` instances (M21 21.11).
    Instances {
        /// The entity (one that exists before the run).
        entity: EntityId,
        /// The edit.
        edit: InstanceEdit,
    },
}

/// One instance of an `InstancedMesh`: translation, rotation (x, y, z, w), scale, linear
/// colour and custom data.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct InstanceData {
    /// Translation.
    pub translation: [f32; 3],
    /// Rotation quaternion (x, y, z, w; normalized when drawn).
    pub rotation: [f32; 4],
    /// Scale.
    pub scale: [f32; 3],
    /// Linear colour multiplying the vertex colour.
    pub color: [f32; 4],
    /// Custom data the material reads (`input.instance_custom`).
    pub custom: [f32; 4],
}

impl Default for InstanceData {
    fn default() -> Self {
        Self {
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
            color: [1.0; 4],
            custom: [0.0; 4],
        }
    }
}

/// An edit of an entity's instances (Unreal's add / update / remove instance; Godot's
/// `MultiMesh` setters). Updates ship only their range to the renderer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum InstanceEdit {
    /// Append instances.
    Add(Vec<InstanceData>),
    /// Replace instances from `first`.
    Set {
        /// The first replaced.
        first: u32,
        /// New values.
        instances: Vec<InstanceData>,
    },
    /// Remove `count` instances from `first`.
    Remove {
        /// The first removed.
        first: u32,
        /// How many.
        count: u32,
    },
    /// Remove every instance.
    Clear,
    /// Draw only the first `n` (none: all; Godot's `visible_instance_count`).
    Visible(Option<u32>),
}

impl InstanceEdit {
    /// Checks every number is finite, rotations aren't zero and something changes.
    pub fn check(&self) -> Result<(), String> {
        let items = match self {
            Self::Add(items)
            | Self::Set {
                instances: items, ..
            } => items,
            Self::Remove { count: 0, .. } => return Err("instances: removes nothing".to_owned()),
            _ => return Ok(()),
        };
        if items.is_empty() {
            return Err("instances: changes nothing".to_owned());
        }
        match items.iter().position(|i| !i.is_finite()) {
            None => Ok(()),
            Some(at) => Err(format!(
                "instances[{at}]: a NaN, infinite or zero-rotation value"
            )),
        }
    }
}

/// Floats per flattened instance: translation, rotation, scale, colour, custom data.
pub const INSTANCE_FLOATS: usize = 18;

impl InstanceData {
    /// Its flattened floats.
    pub fn to_floats(&self) -> [f32; INSTANCE_FLOATS] {
        let mut out = [0.0; INSTANCE_FLOATS];
        out[0..3].copy_from_slice(&self.translation);
        out[3..7].copy_from_slice(&self.rotation);
        out[7..10].copy_from_slice(&self.scale);
        out[10..14].copy_from_slice(&self.color);
        out[14..18].copy_from_slice(&self.custom);
        out
    }

    /// The instance flattened floats hold.
    pub fn from_floats(f: &[f32; INSTANCE_FLOATS]) -> Self {
        let take = |at: usize| -> [f32; 4] { [f[at], f[at + 1], f[at + 2], f[at + 3]] };
        Self {
            translation: [f[0], f[1], f[2]],
            rotation: take(3),
            scale: [f[7], f[8], f[9]],
            color: take(10),
            custom: take(14),
        }
    }

    /// Instances from flattened floats (a whole number of [`INSTANCE_FLOATS`]).
    pub fn from_flat(values: &[f32]) -> Result<Vec<Self>, String> {
        let (items, rest) = values.as_chunks::<INSTANCE_FLOATS>();
        match rest.is_empty() {
            true => Ok(items.iter().map(Self::from_floats).collect()),
            false => Err(format!(
                "instances: {} floats, not a whole number of {INSTANCE_FLOATS}-float instances",
                values.len()
            )),
        }
    }

    /// Instances flattened.
    pub fn flatten(items: &[Self]) -> Vec<f32> {
        items.iter().flat_map(Self::to_floats).collect()
    }

    /// Whether every number is finite and the rotation isn't zero.
    pub fn is_finite(&self) -> bool {
        let finite = self
            .translation
            .iter()
            .chain(&self.rotation)
            .chain(&self.scale)
            .chain(&self.color)
            .chain(&self.custom)
            .all(|x| x.is_finite());
        finite && self.rotation.iter().any(|x| *x != 0.0)
    }
}

/// An asset op and whether the play session records it (off for content the script makes again
/// on replay, e.g. a mesh it rewrites every tick).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetCommand {
    /// The op.
    pub op: AssetOp,
    /// Recorded in the session's command log (the default).
    pub record: bool,
}

/// An asset command a run issued, waiting for the play world's asset owner to apply it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueuedAsset {
    /// `script:<module>`.
    pub actor: String,
    /// The processor whose run issued it (M21 21.111: the leak report's maker; empty: unknown).
    #[serde(default)]
    pub processor: String,
    /// The tick the run was in.
    pub tick: u64,
    /// The id a create makes ([`TransientId::scripted`]); `None` for other ops.
    pub created: Option<TransientId>,
    /// The command.
    pub command: AssetCommand,
}

/// The play world's queue of script asset commands, in apply order (a world resource; the
/// assets module drains it after the simulation advances).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AssetQueue(pub Vec<QueuedAsset>);

impl AssetQueue {
    /// Takes every queued command, oldest first.
    pub fn take(&mut self) -> Vec<QueuedAsset> {
        std::mem::take(&mut self.0)
    }
}

impl AssetOp {
    /// The kind of asset this op creates, if it creates one.
    pub fn creates(&self) -> Option<TransientKind> {
        match self {
            Self::CreateMesh(_) => Some(TransientKind::Mesh),
            Self::CreateMaterial { .. } => Some(TransientKind::Material),
            Self::CreateTexture(_) | Self::CreateTextureArray(_) => Some(TransientKind::Texture),
            Self::CreateEffect(_) => Some(TransientKind::Effect),
            _ => None,
        }
    }

    /// Checks the op's own shape: stream lengths, indices, finite numbers, sizes and that an
    /// existing id names the kind the op changes. What the assets hold is checked when it applies.
    pub fn check(&self) -> Result<(), String> {
        match self {
            Self::CreateMesh(arrays) => arrays.check(),
            Self::ReplaceMesh(id, arrays) => kind(*id, TransientKind::Mesh).and(arrays.check()),
            Self::PatchMesh(id, patch) => kind(*id, TransientKind::Mesh).and(patch.check()),
            Self::CreateMaterial { parent, params } => {
                match parent.is_empty() {
                    true => Err("material parent: empty reference".to_owned()),
                    false => Ok(()),
                }?;
                check_params(params)
            }
            Self::SetParams(id, params) => {
                kind(*id, TransientKind::Material).and(check_params(params))
            }
            Self::CreateTexture(image) => image.check(),
            Self::CreateTextureArray(layers) => {
                layers.iter().try_for_each(TextureImage::check)?;
                array::ArrayLayout::of(layers).map(|_| ())
            }
            Self::CreateEffect(text) => check_effect_text(text),
            Self::PatchTexture(id, patch) => kind(*id, TransientKind::Texture).and(patch.check()),
            Self::Release(_) => Ok(()),
            Self::DrawMaterial { target, material } => {
                kind(*target, TransientKind::Texture)?;
                match material.trim().is_empty() {
                    true => Err("draw material: empty material reference".to_owned()),
                    false => Ok(()),
                }
            }
            Self::StampMaterial {
                target,
                material,
                at,
            } => {
                kind(*target, TransientKind::Texture)?;
                at.check()?;
                match material.trim().is_empty() {
                    true => Err("stamp material: empty material reference".to_owned()),
                    false => Ok(()),
                }
            }
            Self::Instances { edit, .. } => edit.check(),
        }
    }
}

/// The longest effect description a script may send.
pub const MAX_EFFECT_TEXT: usize = 256 * 1024;

/// Refuses an empty or over-long effect description (its content is the host's to check).
fn check_effect_text(text: &str) -> Result<(), String> {
    match text.len() {
        0 => Err("an effect needs a description (`.vfx.ron` text)".to_owned()),
        n if n > MAX_EFFECT_TEXT => Err(format!(
            "an effect description of {n} bytes; at most {MAX_EFFECT_TEXT}"
        )),
        _ => Ok(()),
    }
}

fn kind(id: TransientId, expected: TransientKind) -> Result<(), String> {
    match id.kind() == expected {
        true => Ok(()),
        false => Err(format!("{id} is a {}, not a {expected}", id.kind())),
    }
}

impl MeshArrays {
    /// Checks the streams agree with the positions, the indices make whole triangles of
    /// existing vertices, and every number is finite.
    pub fn check(&self) -> Result<(), String> {
        let n = self.positions.len();
        if n == 0 || self.indices.is_empty() || !self.indices.len().is_multiple_of(3) {
            return Err(format!(
                "mesh: needs vertices and whole triangles ({n} positions, {} indices)",
                self.indices.len()
            ));
        }
        for (name, len) in self.stream_lens() {
            if len != 0 && len != n {
                return Err(format!(
                    "mesh {name}: {len} entries for {n} positions (give one per vertex, or none)"
                ));
            }
        }
        if !self.joints.is_empty() || !self.weights.is_empty() {
            return Err(
                "mesh: script meshes aren't skinned (joints and weights are read only)".to_owned(),
            );
        }
        indices_below(&self.indices, n)?;
        finite_streams(&self.streams(), 0)
    }

    /// Merges vertices whose every attribute is bit-identical (Godot's `SurfaceTool.index`):
    /// the first occurrence keeps its place, later ones are dropped and the indices (or `0..n`
    /// when there are none) point at the survivor. Streams must already agree with the
    /// positions ([`check`](Self::check)).
    #[must_use]
    pub fn indexed(self) -> Self {
        let n = self.positions.len();
        let corners: Vec<u32> = match self.indices.is_empty() {
            true => (0..n as u32).collect(),
            false => self.indices.clone(),
        };
        let mut first = std::collections::HashMap::<Vec<u32>, u32>::with_capacity(n);
        let mut remap = Vec::with_capacity(n);
        let mut kept = Vec::with_capacity(n);
        for v in 0..n {
            let next = kept.len() as u32;
            let at = *first.entry(self.vertex_bits(v)).or_insert(next);
            if at == next {
                kept.push(v);
            }
            remap.push(at);
        }
        let pick = |len: usize| kept.iter().copied().filter(move |&v| v < len);
        Self {
            positions: pick(n).map(|v| self.positions[v]).collect(),
            normals: pick(self.normals.len()).map(|v| self.normals[v]).collect(),
            tangents: pick(self.tangents.len())
                .map(|v| self.tangents[v])
                .collect(),
            uv0: pick(self.uv0.len()).map(|v| self.uv0[v]).collect(),
            uv1: pick(self.uv1.len()).map(|v| self.uv1[v]).collect(),
            colors: pick(self.colors.len()).map(|v| self.colors[v]).collect(),
            custom0: pick(self.custom0.len()).map(|v| self.custom0[v]).collect(),
            custom1: pick(self.custom1.len()).map(|v| self.custom1[v]).collect(),
            custom2: pick(self.custom2.len()).map(|v| self.custom2[v]).collect(),
            custom3: pick(self.custom3.len()).map(|v| self.custom3[v]).collect(),
            joints: pick(self.joints.len()).map(|v| self.joints[v]).collect(),
            weights: pick(self.weights.len()).map(|v| self.weights[v]).collect(),
            indices: corners
                .iter()
                .map(|&i| remap.get(i as usize).copied().unwrap_or(i))
                .collect(),
        }
    }

    /// Vertex `v`'s attributes as bits (the merge key of [`indexed`](Self::indexed)).
    fn vertex_bits(&self, v: usize) -> Vec<u32> {
        fn add<const N: usize>(key: &mut Vec<u32>, stream: &[[f32; N]], v: usize) {
            if let Some(values) = stream.get(v) {
                key.extend(values.iter().map(|x| x.to_bits()));
            }
        }
        let mut key = Vec::with_capacity(18);
        add(&mut key, &self.positions, v);
        add(&mut key, &self.normals, v);
        add(&mut key, &self.tangents, v);
        add(&mut key, &self.uv0, v);
        add(&mut key, &self.uv1, v);
        add(&mut key, &self.colors, v);
        for custom in self.customs() {
            add(&mut key, custom, v);
        }
        add(&mut key, &self.weights, v);
        if let Some(joints) = self.joints.get(v) {
            key.extend(joints.iter().map(|&j| u32::from(j)));
        }
        key
    }

    /// The four custom streams, `custom0` first.
    pub fn customs(&self) -> [&Vec<[f32; 4]>; 4] {
        [&self.custom0, &self.custom1, &self.custom2, &self.custom3]
    }

    fn stream_lens(&self) -> [(&'static str, usize); 11] {
        [
            ("normals", self.normals.len()),
            ("tangents", self.tangents.len()),
            ("uv0", self.uv0.len()),
            ("uv1", self.uv1.len()),
            ("colors", self.colors.len()),
            ("custom0", self.custom0.len()),
            ("custom1", self.custom1.len()),
            ("custom2", self.custom2.len()),
            ("custom3", self.custom3.len()),
            ("joints", self.joints.len()),
            ("weights", self.weights.len()),
        ]
    }

    fn streams(&self) -> [(&'static str, &[f32], usize); 10] {
        [
            ("positions", self.positions.as_flattened(), 3),
            ("normals", self.normals.as_flattened(), 3),
            ("tangents", self.tangents.as_flattened(), 4),
            ("uv0", self.uv0.as_flattened(), 2),
            ("uv1", self.uv1.as_flattened(), 2),
            ("colors", self.colors.as_flattened(), 4),
            ("custom0", self.custom0.as_flattened(), 4),
            ("custom1", self.custom1.as_flattened(), 4),
            ("custom2", self.custom2.as_flattened(), 4),
            ("custom3", self.custom3.as_flattened(), 4),
        ]
    }
}

impl MeshPatch {
    /// Checks the given streams agree in length, something changes, and every number is finite.
    pub fn check(&self) -> Result<(), String> {
        let lens = [
            ("positions", self.positions.len()),
            ("normals", self.normals.len()),
            ("tangents", self.tangents.len()),
            ("uv0", self.uv0.len()),
            ("uv1", self.uv1.len()),
            ("colors", self.colors.len()),
        ];
        let mut given = lens.iter().filter(|(_, n)| *n > 0);
        if let Some((_, count)) = given.next()
            && let Some((name, n)) = given.find(|(_, n)| n != count)
        {
            return Err(format!(
                "mesh patch {name}: {n} entries, but the other streams give {count}"
            ));
        }
        if lens.iter().all(|(_, n)| *n == 0) && self.indices.is_empty() {
            return Err("mesh patch: changes nothing".to_owned());
        }
        let streams = [
            ("positions", self.positions.as_flattened(), 3),
            ("normals", self.normals.as_flattened(), 3),
            ("tangents", self.tangents.as_flattened(), 4),
            ("uv0", self.uv0.as_flattened(), 2),
            ("uv1", self.uv1.as_flattened(), 2),
            ("colors", self.colors.as_flattened(), 4),
        ];
        finite_streams(&streams, self.first_vertex as usize)
    }
}

/// Refuses an index at or past `n` vertices.
fn indices_below(indices: &[u32], n: usize) -> Result<(), String> {
    match indices.iter().enumerate().find(|(_, i)| **i as usize >= n) {
        None => Ok(()),
        Some((at, bad)) => Err(format!(
            "mesh indices[{at}]: {bad} is past the last vertex ({n} vertices)"
        )),
    }
}

/// Refuses NaN and infinity in `(name, values, width)` streams (`offset`: their first vertex).
fn finite_streams(streams: &[(&str, &[f32], usize)], offset: usize) -> Result<(), String> {
    for &(name, values, width) in streams {
        if let Some(i) = values.iter().position(|v| !v.is_finite()) {
            return Err(format!(
                "mesh {name}[{}]: NaN or infinite value",
                offset + i / width
            ));
        }
    }
    Ok(())
}

fn check_params(params: &[Param]) -> Result<(), String> {
    params.iter().try_for_each(Param::check)
}

impl Param {
    /// `name` set to `value`.
    pub fn new(name: impl Into<String>, value: ParamValue) -> Self {
        Self {
            name: name.into(),
            value,
        }
    }

    /// A number.
    pub fn scalar(name: impl Into<String>, value: f32) -> Self {
        Self::new(name, ParamValue::Scalar(value))
    }

    /// A vector or linear colour (1 to 4 numbers).
    pub fn vector(name: impl Into<String>, value: &[f32]) -> Self {
        Self::new(name, ParamValue::Vector(value.to_vec()))
    }

    /// A texture reference.
    pub fn texture(name: impl Into<String>, reference: impl Into<String>) -> Self {
        Self::new(name, ParamValue::Texture(reference.into()))
    }

    /// Any field value, as JSON text.
    pub fn json(name: impl Into<String>, json: impl Into<String>) -> Self {
        Self::new(name, ParamValue::Json(json.into()))
    }

    /// Checks the name is given and the value is well formed (1–4 finite numbers, a reference,
    /// non-empty JSON).
    pub fn check(&self) -> Result<(), String> {
        let bad = |why: &str| Err(format!("material parameter {:?}: {why}", self.name));
        if self.name.is_empty() {
            return bad("empty name");
        }
        match &self.value {
            ParamValue::Scalar(v) if !v.is_finite() => bad("NaN or infinite value"),
            ParamValue::Vector(v) if !(1..=4).contains(&v.len()) => {
                bad(&format!("{} numbers; give 1 to 4", v.len()))
            }
            ParamValue::Vector(v) if v.iter().any(|x| !x.is_finite()) => {
                bad("NaN or infinite value")
            }
            ParamValue::Texture(t) | ParamValue::Json(t) if t.is_empty() => bad("empty value"),
            _ => Ok(()),
        }
    }
}

impl TextureImage {
    /// Checks the size and that the bytes fill it exactly.
    pub fn check(&self) -> Result<(), String> {
        for (field, size) in [("width", self.width), ("height", self.height)] {
            if !(1..=MAX_TEXTURE_SIZE).contains(&size) {
                return Err(format!(
                    "texture {field}: {size} is outside 1..={MAX_TEXTURE_SIZE}"
                ));
            }
        }
        let expected = self.width as usize * self.height as usize * self.format.bytes_per_pixel();
        match self.bytes.len() == expected {
            true => Ok(()),
            false => Err(format!(
                "texture bytes: {}×{} {:?} needs {expected} bytes, got {}",
                self.width,
                self.height,
                self.format,
                self.bytes.len()
            )),
        }
    }
}

impl TexturePatch {
    /// Checks the rectangle is non-empty and the bytes are a whole number of texels per pixel.
    pub fn check(&self) -> Result<(), String> {
        let pixels = self.width as usize * self.height as usize;
        match pixels > 0 && !self.bytes.is_empty() && self.bytes.len().is_multiple_of(pixels) {
            true => Ok(()),
            false => Err(format!(
                "texture patch: {}×{} with {} bytes is empty or not whole texels",
                self.width,
                self.height,
                self.bytes.len()
            )),
        }
    }
}

pub mod array;
pub mod values;

#[cfg(test)]
mod tests;
