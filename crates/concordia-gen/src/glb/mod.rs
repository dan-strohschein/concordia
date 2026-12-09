//! A minimal glTF 2.0 binary (GLB) writer: one mesh, one node, positions, normals, uvs (and
//! tangents, a second UV set, colours, joints and weights when the mesh has them), 32-bit indices; optionally a skin (joints
//! as nodes, inverse binds), animation clips and a base-colour texture (M12 12.0a). Keys are
//! sorted, so the bytes depend only on the input.

mod clip;
mod skin;

use std::collections::BTreeMap;

use concordia_assets::MeshData;
use serde_json::{Value, json};

use crate::error::GenError;

pub use clip::{GlbChannel, GlbClip};
pub use skin::{GlbJoint, GlbSkin};

const FLOAT: u32 = 5126;
const UNSIGNED_INT: u32 = 5125;
const UNSIGNED_SHORT: u32 = 5123;
const ARRAY_BUFFER: u32 = 34962;
const ELEMENT_ARRAY_BUFFER: u32 = 34963;

/// The binary buffer and its views and accessors, built attribute by attribute.
#[derive(Default)]
struct Bin {
    bytes: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Bin {
    /// Appends one buffer view (4-byte aligned, `target` when it holds vertex or index data)
    /// and returns its index.
    fn view(&mut self, data: &[u8], target: Option<u32>) -> usize {
        while !self.bytes.len().is_multiple_of(4) {
            self.bytes.push(0);
        }
        let mut view =
            json!({"buffer": 0, "byteOffset": self.bytes.len(), "byteLength": data.len()});
        if let Some(target) = target {
            view["target"] = json!(target);
        }
        self.views.push(view);
        self.bytes.extend_from_slice(data);
        self.views.len() - 1
    }

    /// Appends one accessor's data in its own view and returns the accessor's index.
    fn push(&mut self, data: &[u8], target: Option<u32>, accessor: Value) -> usize {
        let mut a = accessor;
        a["bufferView"] = json!(self.view(data, target));
        self.accessors.push(a);
        self.accessors.len() - 1
    }

    /// Vertex attribute floats (an `ARRAY_BUFFER` view).
    fn floats<const N: usize>(&mut self, values: &[[f32; N]], kind: &str, bounds: bool) -> usize {
        self.floats_in(values, kind, bounds, Some(ARRAY_BUFFER))
    }

    /// Floats of `N` components each, in a view with `target`; with min and max when `bounds`.
    fn floats_in<const N: usize>(
        &mut self,
        values: &[[f32; N]],
        kind: &str,
        bounds: bool,
        target: Option<u32>,
    ) -> usize {
        let data: Vec<u8> = values
            .iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let mut accessor = json!({"componentType": FLOAT, "count": values.len(), "type": kind});
        if bounds {
            let lo: Vec<f32> = (0..N)
                .map(|i| values.iter().map(|v| v[i]).fold(f32::MAX, f32::min))
                .collect();
            let hi: Vec<f32> = (0..N)
                .map(|i| values.iter().map(|v| v[i]).fold(f32::MIN, f32::max))
                .collect();
            accessor["min"] = json!(lo);
            accessor["max"] = json!(hi);
        }
        self.push(&data, target, accessor)
    }

    /// Flat floats of `width` components each (animation outputs), in a view with no target.
    fn flat_floats(&mut self, values: &[f32], width: usize, kind: &str) -> usize {
        debug_assert!(width > 0 && values.len().is_multiple_of(width));
        let data: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        let accessor = json!({"componentType": FLOAT, "count": values.len() / width, "type": kind});
        self.push(&data, None, accessor)
    }

    /// Four joint indices per vertex (JOINTS_0).
    fn joints(&mut self, values: &[[u16; 4]]) -> usize {
        let data: Vec<u8> = values
            .iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let accessor =
            json!({"componentType": UNSIGNED_SHORT, "count": values.len(), "type": "VEC4"});
        self.push(&data, Some(ARRAY_BUFFER), accessor)
    }
}

/// A base-colour texture: RGBA8 pixels, row by row, stored as an embedded PNG.
#[derive(Debug, Clone, PartialEq)]
pub struct GlbTexture {
    /// The image's and material's name (the import's `texture/<name>` and `material/<name>`).
    pub name: String,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width × height × 4` bytes.
    pub rgba: Vec<u8>,
}

/// What [`write_glb_model`] writes: a mesh, optionally skinned, animated and textured.
#[derive(Debug, Clone, Copy)]
pub struct GlbModel<'a> {
    /// The mesh (its `joints` index the skin's joints when there is one).
    pub mesh: &'a MeshData,
    /// The skin deforming the mesh.
    pub skin: Option<&'a GlbSkin>,
    /// Clips over the skin's joints (they need a skin).
    pub clips: &'a [GlbClip],
    /// The mesh's base-colour texture.
    pub base_color: Option<&'a GlbTexture>,
}

impl<'a> GlbModel<'a> {
    /// Just `mesh`: no skin, clips or texture.
    pub fn mesh(mesh: &'a MeshData) -> Self {
        Self {
            mesh,
            skin: None,
            clips: &[],
            base_color: None,
        }
    }
}

/// `mesh` as a GLB file.
pub fn write_glb(mesh: &MeshData) -> Result<Vec<u8>, GenError> {
    write_glb_model(&GlbModel::mesh(mesh))
}

/// `model` as a GLB file; the static mesh's bytes are [`write_glb`]'s.
pub fn write_glb_model(model: &GlbModel<'_>) -> Result<Vec<u8>, GenError> {
    check_model(model)?;
    let mesh = model.mesh;
    let n = mesh.positions.len();
    let mut bin = Bin::default();
    let mut attributes = json!({
        "POSITION": bin.floats(&mesh.positions, "VEC3", true),
        "NORMAL": bin.floats(&mesh.normals, "VEC3", false),
        "TEXCOORD_0": bin.floats(&mesh.uv0, "VEC2", false),
    });
    if mesh.tangents.len() == n {
        attributes["TANGENT"] = json!(bin.floats(&mesh.tangents, "VEC4", false));
    }
    if mesh.uv1.len() == n {
        attributes["TEXCOORD_1"] = json!(bin.floats(&mesh.uv1, "VEC2", false));
    }
    if mesh.colors.len() == n {
        attributes["COLOR_0"] = json!(bin.floats(&mesh.colors, "VEC4", false));
    }
    if mesh.joints.len() == n && mesh.weights.len() == n {
        attributes["JOINTS_0"] = json!(bin.joints(&mesh.joints));
        attributes["WEIGHTS_0"] = json!(bin.floats(&mesh.weights, "VEC4", false));
    }
    let index_bytes: Vec<u8> = mesh.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
    let indices = bin.push(
        &index_bytes,
        Some(ELEMENT_ARRAY_BUFFER),
        json!({"componentType": UNSIGNED_INT, "count": mesh.indices.len(), "type": "SCALAR"}),
    );
    let mut doc = json!({
        "asset": {"version": "2.0", "generator": "concordia-gen"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0, "name": skin::MESH_NODE}],
        "meshes": [{"name": "mesh", "primitives": [{"attributes": attributes, "indices": indices, "mode": 4}]}],
    });
    if let Some(texture) = model.base_color {
        add_texture(&mut bin, &mut doc, texture)?;
    }
    if let Some(skin) = model.skin {
        add_skin(&mut bin, &mut doc, skin);
        add_clips(&mut bin, &mut doc, model.clips)?;
    }
    while !bin.bytes.len().is_multiple_of(4) {
        bin.bytes.push(0);
    }
    doc["accessors"] = json!(bin.accessors);
    doc["bufferViews"] = json!(bin.views);
    doc["buffers"] = json!([{"byteLength": bin.bytes.len()}]);
    container(&doc, &bin.bytes)
}

/// Checks the mesh's attributes, the skin, the clips and the texture together.
fn check_model(model: &GlbModel<'_>) -> Result<(), GenError> {
    let mesh = model.mesh;
    let n = mesh.positions.len();
    if n == 0 || mesh.indices.is_empty() {
        return Err(GenError::Output("the mesh is empty".into()));
    }
    if mesh.normals.len() != n
        || mesh.uv0.len() != n
        || mesh.indices.iter().any(|&i| i as usize >= n)
    {
        return Err(GenError::Output(
            "the mesh's attributes don't line up".into(),
        ));
    }
    if let Some(texture) = model.base_color {
        check_texture(texture)?;
    }
    match model.skin {
        Some(skin) => {
            skin.validate()?;
            check_skinned_mesh(mesh, skin.joints.len())?;
            clip::validate(model.clips, skin.joints.len())
        }
        None if !model.clips.is_empty() => {
            Err(GenError::invalid("clips", "clips need a skin to animate"))
        }
        None => Ok(()),
    }
}

/// Every vertex has skin attributes, and its joints are inside a skin of `joints` joints.
fn check_skinned_mesh(mesh: &MeshData, joints: usize) -> Result<(), GenError> {
    let n = mesh.positions.len();
    if mesh.joints.len() != n || mesh.weights.len() != n {
        return Err(GenError::invalid(
            "mesh",
            "a skinned mesh needs joints and weights on every vertex",
        ));
    }
    match mesh
        .joints
        .iter()
        .position(|js| js.iter().any(|&j| usize::from(j) >= joints))
    {
        Some(v) => Err(GenError::invalid(
            "mesh",
            format!("vertex {v} names a joint outside the {joints}-joint skin"),
        )),
        None => Ok(()),
    }
}

/// A non-empty name and `width × height × 4` bytes.
fn check_texture(texture: &GlbTexture) -> Result<(), GenError> {
    let want = u64::from(texture.width) * u64::from(texture.height) * 4;
    if texture.name.is_empty() || want == 0 || texture.rgba.len() as u64 != want {
        return Err(GenError::invalid(
            "base_color",
            format!(
                "texture {:?}: {} bytes for {} × {} pixels",
                texture.name,
                texture.rgba.len(),
                texture.width,
                texture.height
            ),
        ));
    }
    Ok(())
}

/// The embedded PNG, its sampler (nearest, so palette swatches stay exact) and the material.
fn add_texture(bin: &mut Bin, doc: &mut Value, texture: &GlbTexture) -> Result<(), GenError> {
    const NEAREST: u32 = 9728;
    const NEAREST_MIPMAP_NEAREST: u32 = 9984;
    let png = crate::texture::png(texture.width, texture.height, &texture.rgba)?;
    let view = bin.view(&png, None);
    doc["images"] = json!([{"bufferView": view, "mimeType": "image/png", "name": texture.name}]);
    doc["samplers"] = json!([{"magFilter": NEAREST, "minFilter": NEAREST_MIPMAP_NEAREST}]);
    doc["textures"] = json!([{"sampler": 0, "source": 0}]);
    doc["materials"] = json!([{
        "name": texture.name,
        "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "metallicFactor": 0.0, "roughnessFactor": 0.8},
    }]);
    doc["meshes"][0]["primitives"][0]["material"] = json!(0);
    Ok(())
}

/// Joint `j` is node `j + 1` (node 0 is the mesh).
fn joint_node(j: usize) -> usize {
    j + 1
}

/// The joints as nodes under the scene, the mesh node's skin and its inverse binds.
fn add_skin(bin: &mut Bin, doc: &mut Value, skin: &GlbSkin) {
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); skin.joints.len()];
    let mut roots = vec![0];
    for (j, joint) in skin.joints.iter().enumerate() {
        match joint.parent {
            Some(p) => children[p].push(joint_node(j)),
            None => roots.push(joint_node(j)),
        }
    }
    let nodes = doc["nodes"].as_array_mut().expect("the mesh node");
    nodes[0]["skin"] = json!(0);
    for (joint, kids) in skin.joints.iter().zip(children) {
        let mut node = json!({
            "name": joint.name, "translation": joint.translation,
            "rotation": joint.rotation, "scale": joint.scale,
        });
        if !kids.is_empty() {
            node["children"] = json!(kids);
        }
        nodes.push(node);
    }
    doc["scenes"][0]["nodes"] = json!(roots);
    let binds: Vec<[f32; 16]> = skin.joints.iter().map(|j| j.inverse_bind).collect();
    let accessor = bin.floats_in(&binds, "MAT4", false, None);
    let joints: Vec<usize> = (0..skin.joints.len()).map(joint_node).collect();
    doc["skins"] = json!([{"inverseBindMatrices": accessor, "joints": joints}]);
}

/// Each clip as an animation, one sampler per channel; equal key times share an accessor.
fn add_clips(bin: &mut Bin, doc: &mut Value, clips: &[GlbClip]) -> Result<(), GenError> {
    if clips.is_empty() {
        return Ok(());
    }
    let mut inputs: BTreeMap<Vec<u32>, usize> = BTreeMap::new();
    let mut animations = Vec::with_capacity(clips.len());
    for clip in clips {
        let mut channels = Vec::with_capacity(clip.channels.len());
        let mut samplers = Vec::with_capacity(clip.channels.len());
        for (i, channel) in clip.channels.iter().enumerate() {
            let key: Vec<u32> = channel.times.iter().map(|t| t.to_bits()).collect();
            let input = *inputs.entry(key).or_insert_with(|| {
                let times: Vec<[f32; 1]> = channel.times.iter().map(|t| [*t]).collect();
                bin.floats_in(&times, "SCALAR", true, None)
            });
            let width = channel.width()?;
            let kind = if width == 4 { "VEC4" } else { "VEC3" };
            let output = bin.flat_floats(&channel.values, width, kind);
            samplers.push(json!({
                "input": input, "output": output, "interpolation": channel.interpolation_name(),
            }));
            channels.push(json!({
                "sampler": i,
                "target": {"node": joint_node(channel.joint), "path": channel.path_name()},
            }));
        }
        animations.push(json!({"name": clip.name, "channels": channels, "samplers": samplers}));
    }
    doc["animations"] = json!(animations);
    Ok(())
}

/// The GLB container: header, the JSON chunk (space-padded) and the binary chunk.
fn container(doc: &Value, bin: &[u8]) -> Result<Vec<u8>, GenError> {
    let mut text = serde_json::to_vec(doc).map_err(|e| GenError::Output(e.to_string()))?;
    while !text.len().is_multiple_of(4) {
        text.push(b' ');
    }
    let total = 12 + 8 + text.len() + 8 + bin.len();
    let total = u32::try_from(total)
        .map_err(|_| GenError::Output(format!("a GLB of {total} bytes is over 4 GiB")))?;
    let mut out = Vec::with_capacity(total as usize);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&total.to_le_bytes());
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&text);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(bin);
    Ok(out)
}
