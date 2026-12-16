//! Transient meshes: whole-mesh checks and sub-range updates (Unreal's Dynamic Mesh shape).

use std::ops::Range;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::TransientError;
use crate::data::MeshData;

/// Most vertices (and indices) one transient mesh may hold.
pub const MAX_TRANSIENT_VERTICES: usize = 1 << 24;

/// Checks a whole mesh: stream lengths, index range, finite values and size limits. Meshlets
/// are dropped (runtime meshes draw on the classic path) and the bounds recomputed.
pub(crate) fn checked_mesh(mut mesh: MeshData) -> Result<MeshData, TransientError> {
    if mesh.positions.len() > MAX_TRANSIENT_VERTICES || mesh.indices.len() > MAX_TRANSIENT_VERTICES
    {
        return Err(TransientError::mesh(
            "positions",
            format!("at most {MAX_TRANSIENT_VERTICES} vertices and indices"),
        ));
    }
    mesh.validate()
        .map_err(|e| TransientError::mesh("streams", e.to_string()))?;
    finite_streams(&mesh)?;
    mesh.meshlets.clear();
    mesh.aabb = MeshData::compute_aabb(&mesh.positions);
    Ok(mesh)
}

/// New values for part of a mesh's vertex streams and of its index list. Empty streams are
/// left alone; the others all hold the same number of vertices, from `first_vertex`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct MeshRange {
    /// The first vertex the streams replace.
    pub first_vertex: u32,
    /// Positions.
    pub positions: Vec<[f32; 3]>,
    /// Unit normals.
    pub normals: Vec<[f32; 3]>,
    /// Tangents (xyz) with bitangent sign (w).
    pub tangents: Vec<[f32; 4]>,
    /// First UV set.
    pub uv0: Vec<[f32; 2]>,
    /// Second UV set (only if the mesh has one).
    pub uv1: Vec<[f32; 2]>,
    /// Vertex colors (only if the mesh has them).
    pub colors: Vec<[f32; 4]>,
    /// The first index `indices` replaces.
    pub first_index: u32,
    /// Triangle-list indices (each below the vertex count).
    pub indices: Vec<u32>,
}

/// The vertices and indices an update changed (empty ranges: none).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MeshChanges {
    /// Changed vertices.
    pub vertices: Range<u32>,
    /// Changed indices.
    pub indices: Range<u32>,
}

impl MeshChanges {
    /// Both changes together (the smallest ranges covering both).
    pub fn union(&self, other: &Self) -> Self {
        Self {
            vertices: hull(&self.vertices, &other.vertices),
            indices: hull(&self.indices, &other.indices),
        }
    }

    /// Whether nothing changed.
    pub fn is_empty(&self) -> bool {
        self.vertices.is_empty() && self.indices.is_empty()
    }
}

fn hull(a: &Range<u32>, b: &Range<u32>) -> Range<u32> {
    match (a.is_empty(), b.is_empty()) {
        (true, _) => b.clone(),
        (_, true) => a.clone(),
        _ => a.start.min(b.start)..a.end.max(b.end),
    }
}

impl MeshRange {
    /// The part of `mesh` that `changes` covers, as a range update of the streams it has (what
    /// a reader re-sends of a mesh that only changed there).
    pub fn of(mesh: &MeshData, changes: &MeshChanges) -> Self {
        let v = changes.vertices.start as usize..changes.vertices.end as usize;
        let i = changes.indices.start as usize..changes.indices.end as usize;
        let part = |stream: &[_]| stream.get(v.clone()).map(<[_]>::to_vec).unwrap_or_default();
        let part2 =
            |stream: &[[f32; 2]]| stream.get(v.clone()).map(<[_]>::to_vec).unwrap_or_default();
        let part4 =
            |stream: &[[f32; 4]]| stream.get(v.clone()).map(<[_]>::to_vec).unwrap_or_default();
        Self {
            first_vertex: changes.vertices.start,
            positions: part(&mesh.positions),
            normals: part(&mesh.normals),
            tangents: part4(&mesh.tangents),
            uv0: part2(&mesh.uv0),
            uv1: part2(&mesh.uv1),
            colors: part4(&mesh.colors),
            first_index: changes.indices.start,
            indices: mesh.indices.get(i).map(<[_]>::to_vec).unwrap_or_default(),
        }
    }

    /// Checks the range against `mesh` and writes it; returns what changed. On error `mesh` is
    /// unchanged.
    pub fn apply(&self, mesh: &mut MeshData) -> Result<MeshChanges, TransientError> {
        let changes = self.check(mesh)?;
        self.write(mesh);
        Ok(changes)
    }

    /// Checks the range against `mesh` and returns what it changes.
    fn check(&self, mesh: &MeshData) -> Result<MeshChanges, TransientError> {
        let vertices = self.vertex_range(mesh)?;
        let indices = self.index_range(mesh)?;
        if vertices.is_empty() && indices.is_empty() {
            return Err(TransientError::mesh("range", "changes nothing"));
        }
        finite(
            &[
                ("positions", self.positions.as_flattened(), 3),
                ("normals", self.normals.as_flattened(), 3),
                ("tangents", self.tangents.as_flattened(), 4),
                ("uv0", self.uv0.as_flattened(), 2),
                ("uv1", self.uv1.as_flattened(), 2),
                ("colors", self.colors.as_flattened(), 4),
            ],
            self.first_vertex as usize,
        )?;
        Ok(MeshChanges { vertices, indices })
    }

    /// Writes the range into `mesh` (already checked); positions recompute the bounds.
    fn write(&self, mesh: &mut MeshData) {
        let at = self.first_vertex as usize;
        splice(&mut mesh.positions, at, &self.positions);
        splice(&mut mesh.normals, at, &self.normals);
        splice(&mut mesh.tangents, at, &self.tangents);
        splice(&mut mesh.uv0, at, &self.uv0);
        splice(&mut mesh.uv1, at, &self.uv1);
        splice(&mut mesh.colors, at, &self.colors);
        splice(&mut mesh.indices, self.first_index as usize, &self.indices);
        if !self.positions.is_empty() {
            mesh.aabb = MeshData::compute_aabb(&mesh.positions);
        }
    }

    /// The vertices the streams cover; they must agree in length and fit the mesh.
    fn vertex_range(&self, mesh: &MeshData) -> Result<Range<u32>, TransientError> {
        let streams = [
            ("positions", self.positions.len(), mesh.positions.len()),
            ("normals", self.normals.len(), mesh.normals.len()),
            ("tangents", self.tangents.len(), mesh.tangents.len()),
            ("uv0", self.uv0.len(), mesh.uv0.len()),
            ("uv1", self.uv1.len(), mesh.uv1.len()),
            ("colors", self.colors.len(), mesh.colors.len()),
        ];
        let given: Vec<_> = streams.iter().filter(|(_, n, _)| *n > 0).collect();
        let Some((_, count, _)) = given.first() else {
            return Ok(0..0);
        };
        for (name, n, held) in &given {
            if n != count {
                return Err(TransientError::mesh(
                    *name,
                    format!("{n} entries, but the other streams give {count}"),
                ));
            }
            if *held == 0 {
                return Err(TransientError::mesh(
                    *name,
                    "the mesh has no such stream; update it whole",
                ));
            }
        }
        span(
            self.first_vertex,
            *count,
            mesh.positions.len(),
            "first_vertex",
        )
    }

    /// The indices replaced; they must fit the list and name existing vertices.
    fn index_range(&self, mesh: &MeshData) -> Result<Range<u32>, TransientError> {
        if let Some((i, bad)) = self
            .indices
            .iter()
            .enumerate()
            .find(|(_, v)| **v as usize >= mesh.positions.len())
        {
            return Err(TransientError::mesh(
                format!("indices[{i}]"),
                format!("{bad} is past the last vertex ({})", mesh.positions.len()),
            ));
        }
        span(
            self.first_index,
            self.indices.len(),
            mesh.indices.len(),
            "first_index",
        )
    }
}

/// `first..first + count`, which must lie within `len` (as `field`).
fn span(first: u32, count: usize, len: usize, field: &str) -> Result<Range<u32>, TransientError> {
    let end = first as usize + count;
    match end <= len {
        true => Ok(first..end as u32),
        false => Err(TransientError::mesh(
            field,
            format!("{first}..{end} runs past the end ({len})"),
        )),
    }
}

fn splice<T: Copy>(stream: &mut [T], at: usize, values: &[T]) {
    if let Some(target) = stream.get_mut(at..at + values.len()) {
        target.copy_from_slice(values);
    }
}

/// Refuses NaN and infinity in any of a mesh's float streams.
fn finite_streams(mesh: &MeshData) -> Result<(), TransientError> {
    finite(
        &[
            ("positions", mesh.positions.as_flattened(), 3),
            ("normals", mesh.normals.as_flattened(), 3),
            ("tangents", mesh.tangents.as_flattened(), 4),
            ("uv0", mesh.uv0.as_flattened(), 2),
            ("uv1", mesh.uv1.as_flattened(), 2),
            ("colors", mesh.colors.as_flattened(), 4),
            ("weights", mesh.weights.as_flattened(), 4),
            ("custom0", mesh.custom0.as_flattened(), 4),
            ("custom1", mesh.custom1.as_flattened(), 4),
            ("custom2", mesh.custom2.as_flattened(), 4),
            ("custom3", mesh.custom3.as_flattened(), 4),
        ],
        0,
    )
}

/// Refuses NaN and infinity in `(name, values, width)` streams (`offset`: their first vertex).
fn finite(streams: &[(&str, &[f32], usize)], offset: usize) -> Result<(), TransientError> {
    for &(name, values, width) in streams {
        if let Some(i) = values.iter().position(|v| !v.is_finite()) {
            return Err(TransientError::mesh(
                format!("{name}[{}]", offset + i / width),
                "NaN or infinite value",
            ));
        }
    }
    Ok(())
}
