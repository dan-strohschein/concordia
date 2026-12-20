//! `KHR_texture_transform` and `texCoord` (M5 5.0): each texture's UV set and transform reach its
//! material slot, and the mesh keeps both UV sets. The sample is written here.

mod common;

use std::path::Path;

use common::Project;
use concordia_assets::{MaterialNode, SURFACE, Slab, TextureUv, UvSet};

/// A 1×1 white PNG.
const PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR4nGP4DwQACfsD/fteaysAAAAASUVORK5CYII=";

/// One triangle with two UV sets: positions, TEXCOORD_0, TEXCOORD_1, indices.
fn buffer() -> Vec<u8> {
    let floats: [f32; 21] = [
        0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, // positions
        0.0, 0.0, 1.0, 0.0, 0.0, 1.0, // uv0
        0.5, 0.5, 0.75, 0.5, 0.5, 0.75, // uv1
    ];
    let mut bytes: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
    bytes.extend([0u16, 1, 2].iter().flat_map(|i| i.to_le_bytes()));
    bytes.extend([0, 0]);
    bytes
}

fn gltf() -> String {
    use base64::Engine;
    let data = base64::engine::general_purpose::STANDARD.encode(buffer());
    format!(
        r#"{{
  "asset": {{"version": "2.0"}},
  "extensionsUsed": ["KHR_texture_transform"],
  "extensionsRequired": ["KHR_texture_transform"],
  "buffers": [{{"byteLength": 92, "uri": "data:application/octet-stream;base64,{data}"}}],
  "bufferViews": [
    {{"buffer": 0, "byteOffset": 0, "byteLength": 36}},
    {{"buffer": 0, "byteOffset": 36, "byteLength": 24}},
    {{"buffer": 0, "byteOffset": 60, "byteLength": 24}},
    {{"buffer": 0, "byteOffset": 84, "byteLength": 6}}
  ],
  "accessors": [
    {{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]}},
    {{"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC2"}},
    {{"bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2"}},
    {{"bufferView": 3, "componentType": 5123, "count": 3, "type": "SCALAR"}}
  ],
  "images": [{{"uri": "data:image/png;base64,{PNG}"}}],
  "textures": [{{"source": 0}}],
  "materials": [{{
    "name": "transformed",
    "pbrMetallicRoughness": {{
      "baseColorTexture": {{"index": 0, "extensions": {{"KHR_texture_transform": {{"offset": [0.5, 0.25], "rotation": 0.3, "scale": [2, 3]}}}}}},
      "metallicRoughnessTexture": {{"index": 0, "texCoord": 1}}
    }},
    "normalTexture": {{"index": 0, "extensions": {{"KHR_texture_transform": {{"scale": [4, 4], "texCoord": 1}}}}}},
    "occlusionTexture": {{"index": 0, "texCoord": 1, "extensions": {{"KHR_texture_transform": {{"offset": [0.1, 0.2]}}}}}},
    "emissiveTexture": {{"index": 0, "texCoord": 0, "extensions": {{"KHR_texture_transform": {{"rotation": 1.0, "texCoord": 1}}}}}}
  }}],
  "meshes": [{{"name": "Tri", "primitives": [{{"attributes": {{"POSITION": 0, "TEXCOORD_0": 1, "TEXCOORD_1": 2}}, "indices": 3, "material": 0}}]}}],
  "nodes": [{{"name": "Tri", "mesh": 0}}],
  "scenes": [{{"nodes": [0]}}],
  "scene": 0
}}"#
    )
}

fn surface(material: &concordia_assets::Material) -> Slab {
    match material.node(SURFACE) {
        Some(MaterialNode::Slab(s)) => s.clone(),
        other => panic!("expected one slab, got {other:?}"),
    }
}

#[test]
fn gltf_texture_transform_and_texcoord_are_applied() {
    let mut p = Project::new();
    std::fs::write(p.dir.path().join("uv.gltf"), gltf()).unwrap();
    let report = p.db.import(Path::new("uv.gltf")).unwrap();
    let material =
        p.db.load_material(&Project::sub(&report, "material/transformed"))
            .unwrap();
    let s = surface(&material);
    assert_eq!(
        s.base_color_uv,
        TextureUv {
            set: UvSet::Uv0,
            offset: [0.5, 0.25],
            rotation: 0.3,
            scale: [2.0, 3.0],
            ..TextureUv::default()
        },
        "the transform, in KHR_texture_transform's terms"
    );
    assert_eq!(
        s.metallic_roughness_uv,
        TextureUv {
            set: UvSet::Uv1,
            ..TextureUv::default()
        },
        "no extension: the texture info's texCoord"
    );
    assert_eq!(
        s.normal_uv,
        TextureUv {
            set: UvSet::Uv1,
            scale: [4.0, 4.0],
            ..TextureUv::default()
        },
        "the extension's texCoord overrides the normal texture info's, with its transform"
    );
    assert_eq!(
        s.occlusion_uv,
        TextureUv {
            set: UvSet::Uv1,
            offset: [0.1, 0.2],
            ..TextureUv::default()
        },
        "the occlusion texture's texCoord and its own transform"
    );
    assert_eq!(
        s.emissive_uv,
        TextureUv {
            set: UvSet::Uv1,
            rotation: 1.0,
            ..TextureUv::default()
        },
        "the extension's texCoord overrides the texture info's"
    );
    let mesh =
        p.db.load_mesh(&Project::sub(&report, "mesh/Tri/0"))
            .unwrap();
    assert_eq!(mesh.uv1, [[0.5, 0.5], [0.75, 0.5], [0.5, 0.75]]);
}
