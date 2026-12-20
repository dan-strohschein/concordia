//! Images → textures (`texture/<image>`) and materials (`material/<name>`, one `Slab` each).

use std::collections::BTreeMap;

use concordia_assets::{
    AlphaMode, Artifact, AssetError, AssetKind, AssetRef, FaceCull, ImportOutput, Material, Slab,
    SubIds, TextureUv, UvSet, decode_image, encode,
};
use concordia_import_model::TextureUsage as Usage;

use crate::names::Names;
use crate::source::uri_bytes;

/// Decodes every image used by a material; returns the image index → sub-path map.
pub(crate) fn textures(
    doc: &gltf::Document,
    buffers: &[Vec<u8>],
    read_relative: &dyn Fn(&str) -> Result<Vec<u8>, AssetError>,
    names: &Names,
    out: &mut ImportOutput,
) -> Result<BTreeMap<usize, String>, String> {
    let mut paths = BTreeMap::new();
    for (index, usage) in usages(doc) {
        let image = doc
            .images()
            .nth(index)
            .ok_or_else(|| format!("missing image {index}"))?;
        let bytes = match image.source() {
            gltf::image::Source::View { view, .. } => {
                let buffer = buffers
                    .get(view.buffer().index())
                    .ok_or("image view outside buffers")?;
                buffer
                    .get(view.offset()..view.offset() + view.length())
                    .ok_or("image view out of range")?
                    .to_vec()
            }
            gltf::image::Source::Uri { uri, .. } => uri_bytes(uri, read_relative)?,
        };
        let sub = format!("texture/{}", names.images[index]);
        let texture = decode_image(&bytes, &usage.settings()).map_err(|e| format!("{sub}: {e}"))?;
        out.artifacts.insert(
            sub.clone(),
            Artifact {
                kind: AssetKind::Texture,
                bytes: encode(&texture).map_err(|e| e.to_string())?,
            },
        );
        paths.insert(index, sub);
    }
    Ok(paths)
}

/// The first use of each image (base color and emissive are color; normal maps are normals).
fn usages(doc: &gltf::Document) -> BTreeMap<usize, Usage> {
    let mut map = BTreeMap::new();
    let mut note = |tex: Option<gltf::Texture<'_>>, usage| {
        if let Some(t) = tex {
            map.entry(t.source().index()).or_insert(usage);
        }
    };
    for m in doc.materials() {
        let pbr = m.pbr_metallic_roughness();
        note(pbr.base_color_texture().map(|i| i.texture()), Usage::Color);
        note(m.emissive_texture().map(|i| i.texture()), Usage::Color);
        note(m.normal_texture().map(|i| i.texture()), Usage::Normal);
        note(
            pbr.metallic_roughness_texture().map(|i| i.texture()),
            Usage::Data,
        );
        note(m.occlusion_texture().map(|i| i.texture()), Usage::Data);
    }
    map
}

/// Imports every material.
pub(crate) fn materials(
    doc: &gltf::Document,
    images: &BTreeMap<usize, String>,
    names: &Names,
    emission_scale: f32,
    sub_ids: &mut SubIds,
    out: &mut ImportOutput,
) -> Result<(), AssetError> {
    let parent = sub_ids.parent();
    let texture = |t: Option<gltf::Texture<'_>>| -> Option<AssetRef> {
        let sub = images.get(&t?.source().index())?;
        format!("asset:{parent}#{sub}").parse().ok()
    };
    for m in doc.materials() {
        let Some(index) = m.index() else { continue };
        let material = Material {
            alpha_mode: alpha_mode(&m),
            cull: FaceCull::from_double_sided(m.double_sided()),
            unlit: m.unlit(),
            ..Material::from_slab(Slab {
                emissive_strength: slab(&m, &texture).emissive_strength * emission_scale,
                ..slab(&m, &texture)
            })
        };
        let sub = format!("material/{}", names.materials[index]);
        out.artifacts.insert(
            sub,
            Artifact {
                kind: AssetKind::Material,
                bytes: encode(&material)?,
            },
        );
    }
    Ok(())
}

/// glTF's metallic-roughness factors and textures as one slab (specular 0.5: F0 0.04).
fn slab(
    m: &gltf::Material<'_>,
    texture: &dyn Fn(Option<gltf::Texture<'_>>) -> Option<AssetRef>,
) -> Slab {
    let pbr = m.pbr_metallic_roughness();
    Slab {
        base_color: pbr.base_color_factor(),
        base_color_texture: texture(pbr.base_color_texture().map(|i| i.texture())),
        metallic: pbr.metallic_factor(),
        roughness: pbr.roughness_factor(),
        metallic_roughness_texture: texture(pbr.metallic_roughness_texture().map(|i| i.texture())),
        normal_texture: texture(m.normal_texture().map(|n| n.texture())),
        normal_scale: m.normal_texture().map_or(1.0, |n| n.scale()),
        occlusion_texture: texture(m.occlusion_texture().map(|o| o.texture())),
        occlusion_strength: m.occlusion_texture().map_or(1.0, |o| o.strength()),
        emissive: m.emissive_factor(),
        emissive_strength: m.emissive_strength().unwrap_or(1.0),
        emissive_texture: texture(m.emissive_texture().map(|i| i.texture())),
        base_color_uv: pbr
            .base_color_texture()
            .map_or_else(TextureUv::default, |i| info_uv(&i)),
        metallic_roughness_uv: pbr
            .metallic_roughness_texture()
            .map_or_else(TextureUv::default, |i| info_uv(&i)),
        normal_uv: m.normal_texture().map_or_else(TextureUv::default, |n| {
            extension_uv(n.tex_coord(), n.extension_value(TRANSFORM))
        }),
        occlusion_uv: m.occlusion_texture().map_or_else(TextureUv::default, |o| {
            extension_uv(o.tex_coord(), o.extension_value(TRANSFORM))
        }),
        emissive_uv: m
            .emissive_texture()
            .map_or_else(TextureUv::default, |i| info_uv(&i)),
        ..Slab::default()
    }
}

/// The extension giving a texture's UV transform (and a `texCoord` override).
const TRANSFORM: &str = "KHR_texture_transform";

/// A texture info's UV set and transform.
fn info_uv(info: &gltf::texture::Info<'_>) -> TextureUv {
    match info.texture_transform() {
        Some(t) => uv(
            t.tex_coord().unwrap_or(info.tex_coord()),
            t.offset(),
            t.rotation(),
            t.scale(),
        ),
        None => uv(info.tex_coord(), [0.0; 2], 0.0, [1.0; 2]),
    }
}

/// The UV set and transform of a normal or occlusion texture (the crate leaves their extension
/// untyped; an unreadable one is ignored like an unknown extension).
fn extension_uv(tex_coord: u32, extension: Option<&serde_json::Value>) -> TextureUv {
    use gltf::json::extensions::texture::TextureTransform;
    match extension.and_then(|v| serde_json::from_value::<TextureTransform>(v.clone()).ok()) {
        Some(t) => uv(
            t.tex_coord.unwrap_or(tex_coord),
            t.offset.0,
            t.rotation.0,
            t.scale.0,
        ),
        None => uv(tex_coord, [0.0; 2], 0.0, [1.0; 2]),
    }
}

/// glTF's texCoord as a set (sets past the second read the first: meshes keep two) and transform.
fn uv(tex_coord: u32, offset: [f32; 2], rotation: f32, scale: [f32; 2]) -> TextureUv {
    TextureUv {
        set: if tex_coord == 1 {
            UvSet::Uv1
        } else {
            UvSet::Uv0
        },
        offset,
        rotation,
        scale,
        filter: Default::default(),
    }
}

fn alpha_mode(m: &gltf::Material<'_>) -> AlphaMode {
    match m.alpha_mode() {
        gltf::material::AlphaMode::Opaque => AlphaMode::Opaque,
        gltf::material::AlphaMode::Mask => AlphaMode::Mask {
            cutoff: m.alpha_cutoff().unwrap_or(0.5).clamp(0.0, 1.0),
        },
        gltf::material::AlphaMode::Blend => AlphaMode::Blend,
    }
}
