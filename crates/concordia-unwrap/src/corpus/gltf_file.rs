//! glTF entries: every triangle primitive of the default scene, in world space (skinned meshes
//! in their bind pose, as glTF requires).

use std::path::Path;

use gltf::buffer::Source;

use super::CorpusError;

type Mesh = (Vec<[f32; 3]>, Vec<u32>);
type Mat4 = [[f32; 4]; 4];

/// Reads a `.glb` or `.gltf` (external buffers beside it; no data URIs).
pub(super) fn load(
    name: &'static str,
    path: &Path,
    hint: &'static str,
) -> Result<Mesh, CorpusError> {
    if !path.is_file() {
        return Err(CorpusError::Missing {
            name,
            path: path.to_owned(),
            hint,
        });
    }
    let bytes = std::fs::read(path).map_err(|e| CorpusError::load(name, e))?;
    let gltf = gltf::Gltf::from_slice(&bytes).map_err(|e| CorpusError::load(name, e))?;
    let buffers = buffers(name, &gltf, path)?;
    let scene = gltf
        .default_scene()
        .or_else(|| gltf.scenes().next())
        .ok_or_else(|| CorpusError::load(name, "no scene"))?;
    let mut out = (Vec::new(), Vec::new());
    for node in scene.nodes() {
        visit(name, &node, IDENTITY, &buffers, &mut out)?;
    }
    if out.1.is_empty() {
        return Err(CorpusError::load(name, "no triangles"));
    }
    Ok(out)
}

const IDENTITY: Mat4 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

fn buffers(
    name: &'static str,
    gltf: &gltf::Gltf,
    path: &Path,
) -> Result<Vec<Vec<u8>>, CorpusError> {
    gltf.buffers()
        .map(|b| match b.source() {
            Source::Bin => gltf
                .blob
                .clone()
                .ok_or_else(|| CorpusError::load(name, "no GLB binary chunk")),
            Source::Uri(uri) if !uri.starts_with("data:") => {
                let file = path.with_file_name(uri);
                std::fs::read(&file)
                    .map_err(|e| CorpusError::load(name, format!("{}: {e}", file.display())))
            }
            Source::Uri(_) => Err(CorpusError::load(name, "data URIs are not supported")),
        })
        .collect()
}

fn visit(
    name: &'static str,
    node: &gltf::Node<'_>,
    parent: Mat4,
    buffers: &[Vec<u8>],
    out: &mut Mesh,
) -> Result<(), CorpusError> {
    let world = mul(parent, node.transform().matrix());
    if let Some(mesh) = node.mesh() {
        let placed = if node.skin().is_some() {
            IDENTITY
        } else {
            world
        };
        for prim in mesh
            .primitives()
            .filter(|p| p.mode() == gltf::mesh::Mode::Triangles)
        {
            append(name, &prim, placed, buffers, out)?;
        }
    }
    for child in node.children() {
        visit(name, &child, world, buffers, out)?;
    }
    Ok(())
}

fn append(
    name: &'static str,
    prim: &gltf::Primitive<'_>,
    m: Mat4,
    buffers: &[Vec<u8>],
    out: &mut Mesh,
) -> Result<(), CorpusError> {
    let reader = prim.reader(|b| buffers.get(b.index()).map(Vec::as_slice));
    let positions = reader
        .read_positions()
        .ok_or_else(|| CorpusError::load(name, "a primitive has no positions"))?;
    let base = u32::try_from(out.0.len()).map_err(|e| CorpusError::load(name, e))?;
    out.0.extend(positions.map(|p| transform(m, p)));
    let count = out.0.len() as u32 - base;
    match reader.read_indices() {
        Some(indices) => out.1.extend(indices.into_u32().map(|i| i + base)),
        None => out.1.extend(base..base + count - count % 3),
    }
    Ok(())
}

/// `a · b` for column-major matrices.
fn mul(a: Mat4, b: Mat4) -> Mat4 {
    std::array::from_fn(|c| std::array::from_fn(|r| (0..4).map(|k| a[k][r] * b[c][k]).sum()))
}

fn transform(m: Mat4, p: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|r| m[0][r] * p[0] + m[1][r] * p[1] + m[2][r] * p[2] + m[3][r])
}
