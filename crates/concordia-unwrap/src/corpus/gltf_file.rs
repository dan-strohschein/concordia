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

#[cfg(test)]
mod tests {
    use super::*;

    /// Two triangle primitives under a translated parent and a scaled child, external buffer.
    fn write_fixture(dir: &Path) -> std::path::PathBuf {
        let tri: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let mut bin = Vec::new();
        for _ in 0..2 {
            for v in tri.iter().flatten() {
                bin.extend_from_slice(&v.to_le_bytes());
            }
        }
        for (k, idx) in [[0u16, 1, 2], [0, 2, 1]].iter().enumerate() {
            for i in idx {
                bin.extend_from_slice(&i.to_le_bytes());
            }
            if k == 0 {
                bin.extend_from_slice(&[0, 0]);
            }
        }
        std::fs::write(dir.join("two.bin"), &bin).unwrap();
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],
            "nodes":[{{"translation":[10,0,0],"children":[1]}},{{"scale":[2,2,2],"mesh":0}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":2}},{{"attributes":{{"POSITION":1}},"indices":3}}]}}],
            "buffers":[{{"uri":"two.bin","byteLength":{len}}}],
            "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":36}},
              {{"buffer":0,"byteOffset":72,"byteLength":6}},{{"buffer":0,"byteOffset":80,"byteLength":6}}],
            "accessors":[
              {{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}},
              {{"bufferView":1,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}},
              {{"bufferView":2,"componentType":5123,"count":3,"type":"SCALAR"}},
              {{"bufferView":3,"componentType":5123,"count":3,"type":"SCALAR"}}]}}"#,
            len = bin.len()
        );
        let path = dir.join("two.gltf");
        std::fs::write(&path, json).unwrap();
        path
    }

    #[test]
    fn node_transforms_and_primitive_bases_are_applied() {
        let dir = tempfile::tempdir().unwrap();
        let (positions, indices) = load("test", &write_fixture(dir.path()), "test").unwrap();
        let placed = [[10.0, 0.0, 0.0], [12.0, 0.0, 0.0], [10.0, 2.0, 0.0]];
        assert_eq!(positions, [placed, placed].concat());
        assert_eq!(indices, [0, 1, 2, 3, 5, 4]);
    }

    #[test]
    fn a_missing_file_is_reported_as_missing() {
        let dir = tempfile::tempdir().unwrap();
        let err = load("test", &dir.path().join("absent.glb"), "fetch it").unwrap_err();
        assert!(
            matches!(
                err,
                CorpusError::Missing {
                    hint: "fetch it",
                    ..
                }
            ),
            "{err}"
        );
    }

    #[test]
    fn column_major_product_composes_translation_then_scale() {
        let mut t = IDENTITY;
        t[3] = [1.0, 2.0, 3.0, 1.0];
        let mut s = IDENTITY;
        s[0][0] = 2.0;
        s[1][1] = 3.0;
        s[2][2] = 4.0;
        assert_eq!(transform(mul(t, s), [1.0, 1.0, 1.0]), [3.0, 5.0, 7.0]);
        assert_eq!(transform(mul(s, t), [1.0, 1.0, 1.0]), [4.0, 9.0, 16.0]);
    }
}
