//! Material parts → `MeshData` (`mesh/<mesh>/<part>`): V flipped, missing streams left for
//! `finish_mesh`, meshlets per mesh.

use concordia_assets::{AssetKind, ImportOutput, MeshData};
use concordia_import_model::{MeshletContext, attach_meshlets, finish_mesh, insert_artifact};

use crate::group::ObjMesh;

/// The sub-path of one material part.
pub(crate) fn part_sub(mesh_name: &str, part: usize) -> String {
    format!("mesh/{mesh_name}/{part}")
}

/// Imports every part of every mesh, with meshlets per mesh as `meshlets` says; `names` are
/// the meshes' unique names.
pub(crate) fn meshes(
    models: &[tobj::Model],
    meshes: &[ObjMesh],
    names: &[String],
    meshlets: &MeshletContext<'_>,
    out: &mut ImportOutput,
) -> Result<(), String> {
    for (mesh, name) in meshes.iter().zip(names) {
        let mut subs = Vec::new();
        let mut parts = Vec::new();
        for (p, part) in mesh.parts.iter().enumerate() {
            let sub = part_sub(name, p);
            let sources: Vec<&tobj::Mesh> = part.models.iter().map(|m| &models[*m].mesh).collect();
            parts.push(build_part(&sources).map_err(|e| format!("{sub}: {e}"))?);
            subs.push(sub);
        }
        attach_meshlets(&mut parts, meshlets).map_err(|e| format!("mesh/{name}: {e}"))?;
        for (sub, data) in subs.into_iter().zip(parts) {
            insert_artifact(out, sub, AssetKind::Mesh, &data).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// One part from its tobj meshes, finished (normals, UVs, tangents) and validated.
fn build_part(sources: &[&tobj::Mesh]) -> Result<MeshData, String> {
    let mut data = concat(sources)?;
    // 15.2b hooks the UV unwrap (`UvContext`) in here, before `finish_mesh` zero-fills a missing uv0.
    finish_mesh(&mut data)?;
    Ok(data)
}

/// Which optional streams every source has in full (a partial one is dropped with a warning).
struct Streams {
    normals: bool,
    uvs: bool,
    colors: bool,
}

impl Streams {
    fn of(sources: &[&tobj::Mesh]) -> Self {
        Self {
            normals: complete(sources, "vn", 3, |m| &m.normals),
            uvs: complete(sources, "vt", 2, |m| &m.texcoords),
            colors: complete(sources, "vertex color", 3, |m| &m.vertex_color),
        }
    }
}

/// Whether every source has `width` floats of the stream per vertex; warns when some do.
fn complete(
    sources: &[&tobj::Mesh],
    what: &str,
    width: usize,
    stream: impl Fn(&tobj::Mesh) -> &Vec<f32>,
) -> bool {
    let full = |m: &&tobj::Mesh| stream(m).len() == m.positions.len() / 3 * width;
    let all = sources.iter().all(full);
    if !all && sources.iter().any(|m| !stream(m).is_empty()) {
        tracing::warn!(target: "concordia::assets", stream = what, "some OBJ corners have it and some don't; the part ignores it");
    }
    all
}

/// The sources' vertices and triangles in order, with V flipped (OBJ's V points up).
fn concat(sources: &[&tobj::Mesh]) -> Result<MeshData, String> {
    let streams = Streams::of(sources);
    let mut data = MeshData::default();
    for source in sources {
        let base = u32::try_from(data.positions.len())
            .map_err(|_| "more than 2^32 vertices".to_owned())?;
        push_vertices(source, &streams, &mut data)?;
        for index in &source.indices {
            let index = base
                .checked_add(*index)
                .ok_or_else(|| "more than 2^32 vertices".to_owned())?;
            data.indices.push(index);
        }
    }
    Ok(data)
}

fn push_vertices(
    source: &tobj::Mesh,
    streams: &Streams,
    data: &mut MeshData,
) -> Result<(), String> {
    let finite = |values: &[f32], what: &str| match values.iter().all(|v| v.is_finite()) {
        true => Ok(()),
        false => Err(format!("a {what} is not finite")),
    };
    finite(&source.positions, "position")?;
    data.positions
        .extend_from_slice(source.positions.as_chunks::<3>().0);
    if streams.normals {
        finite(&source.normals, "normal")?;
        data.normals
            .extend_from_slice(source.normals.as_chunks::<3>().0);
    }
    if streams.uvs {
        finite(&source.texcoords, "texture coordinate")?;
        data.uv0.extend(
            source
                .texcoords
                .as_chunks::<2>()
                .0
                .iter()
                .map(|[u, v]| [*u, 1.0 - v]),
        );
    }
    if streams.colors {
        finite(&source.vertex_color, "vertex color")?;
        let colors = source.vertex_color.as_chunks::<3>().0;
        data.colors
            .extend(colors.iter().map(|[r, g, b]| [*r, *g, *b, 1.0]));
    }
    Ok(())
}
