//! A static tile (M21 21.100): Detour data for polygons given as they are, with no Recast build
//! (Unreal's static navmesh; a Godot `NavigationMesh`'s baked polygons used as is).

use std::collections::{BTreeMap, BTreeSet};

use crate::error::RecastError;
use crate::ffi;
use crate::tile::TileData;

/// The most vertices a polygon of a static tile has (Detour's `DT_VERTS_PER_POLYGON`).
pub const MAX_POLY_VERTS: usize = 6;

/// No vertex or no neighbour in a polygon's slot (Recast's `RC_MESH_NULL_IDX`).
const NULL_INDEX: u16 = 0xffff;

/// The signed area, doubled, of a polygon's outline seen from above (Σ x·z' − x'·z): Detour's
/// walkable polygons, as Recast builds them, have it negative.
pub fn winding(outline: &[[f32; 3]]) -> f32 {
    (0..outline.len())
        .map(|i| {
            let (a, b) = (outline[i], outline[(i + 1) % outline.len()]);
            a[0] * b[2] - b[0] * a[2]
        })
        .sum()
}

/// Detour data for `polygons` (indices into `vertices`, 3 to [`MAX_POLY_VERTS`] distinct each,
/// either winding) as they are, every one walkable, joined where two share an edge; `agent` is
/// the walkable height, radius and climb its queries read.
pub fn static_tile(
    vertices: &[[f32; 3]],
    polygons: &[Vec<u32>],
    agent: [f32; 3],
) -> Result<TileData, RecastError> {
    check_sizes(vertices, polygons)?;
    let outlines = polygons
        .iter()
        .enumerate()
        .map(|(i, p)| outline(i, p, vertices))
        .collect::<Result<Vec<_>, _>>()?;
    let polys = layout(&outlines);
    let (bmin, bmax) = bounds(vertices);
    let extent = (0..3).map(|i| bmax[i] - bmin[i]).fold(0.0f32, f32::max);
    let quantum = (extent / 60_000.0).max(1.0e-3);
    let [height, radius, climb] = agent;
    let (mut data, mut size) = (std::ptr::null_mut::<u8>(), 0i32);
    // SAFETY: `vertices` is vertex count × 3 floats and `polys` polygon count × 2 ×
    // MAX_POLY_VERTS u16s, both alive across the call (counts checked below 0xffff); bmin and
    // bmax are 3 floats; the shim writes the outputs.
    let code = unsafe {
        ffi::cr_static_tile(
            vertices.as_ptr().cast(),
            vertices.len() as i32,
            polys.as_ptr(),
            outlines.len() as i32,
            MAX_POLY_VERTS as i32,
            bmin.as_ptr(),
            bmax.as_ptr(),
            quantum,
            height,
            radius,
            climb,
            &mut data,
            &mut size,
        )
    };
    match code {
        ffi::CR_OK if !data.is_null() && size > 0 => {
            // SAFETY: the shim returned `size` bytes at `data`, which we copy and then free once.
            let bytes = unsafe { std::slice::from_raw_parts(data, size as usize) }.to_vec();
            // SAFETY: `data` came from the shim and is freed exactly once.
            unsafe { ffi::cr_free(data.cast()) };
            Ok(TileData::from_bytes(bytes))
        }
        ffi::CR_OK => Err(RecastError::Query),
        code => Err(RecastError::from_code(code)),
    }
}

/// Refuses an empty or oversized tile, or a vertex that isn't finite.
fn check_sizes(vertices: &[[f32; 3]], polygons: &[Vec<u32>]) -> Result<(), RecastError> {
    let bad = |m: String| Err(RecastError::Input(m));
    if vertices.is_empty() || polygons.is_empty() {
        return bad("a static tile needs vertices and polygons".into());
    }
    if vertices.len() >= NULL_INDEX as usize || polygons.len() >= NULL_INDEX as usize {
        return bad(format!(
            "{} vertices and {} polygons: a tile holds fewer than {NULL_INDEX} of each",
            vertices.len(),
            polygons.len()
        ));
    }
    match vertices.iter().flatten().all(|v| v.is_finite()) {
        true => Ok(()),
        false => bad("a vertex is not finite".into()),
    }
}

/// Polygon `i`'s vertex indices, checked, in Recast's winding.
fn outline(i: usize, p: &[u32], vertices: &[[f32; 3]]) -> Result<Vec<u16>, RecastError> {
    let distinct: BTreeSet<&u32> = p.iter().collect();
    if !(3..=MAX_POLY_VERTS).contains(&p.len()) || distinct.len() != p.len() {
        return Err(RecastError::Input(format!(
            "polygon {i} has {} vertices; 3 to {MAX_POLY_VERTS} distinct ones",
            p.len()
        )));
    }
    if let Some(v) = p.iter().find(|v| **v as usize >= vertices.len()) {
        return Err(RecastError::Input(format!(
            "polygon {i} names vertex {v} of {}",
            vertices.len()
        )));
    }
    let mut outline: Vec<u16> = p.iter().map(|v| *v as u16).collect();
    let points: Vec<[f32; 3]> = outline.iter().map(|v| vertices[*v as usize]).collect();
    if winding(&points) > 0.0 {
        outline.reverse();
    }
    Ok(outline)
}

/// The least and greatest corners of `vertices`.
fn bounds(vertices: &[[f32; 3]]) -> ([f32; 3], [f32; 3]) {
    vertices.iter().fold(
        ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]),
        |(lo, hi), v| {
            (
                std::array::from_fn(|i| lo[i].min(v[i])),
                std::array::from_fn(|i| hi[i].max(v[i])),
            )
        },
    )
}

/// `outlines` in rcPolyMesh's layout: per polygon its vertices then each edge's neighbour (the
/// one other polygon with that edge, else none), each half padded to [`MAX_POLY_VERTS`].
fn layout(outlines: &[Vec<u16>]) -> Vec<u16> {
    let edge = |o: &[u16], k: usize| {
        let (a, b) = (o[k], o[(k + 1) % o.len()]);
        (a.min(b), a.max(b))
    };
    let mut owners: BTreeMap<(u16, u16), Vec<u16>> = BTreeMap::new();
    for (i, o) in outlines.iter().enumerate() {
        for k in 0..o.len() {
            owners.entry(edge(o, k)).or_default().push(i as u16);
        }
    }
    let mut out = Vec::with_capacity(outlines.len() * 2 * MAX_POLY_VERTS);
    for (i, o) in outlines.iter().enumerate() {
        let mut verts = [NULL_INDEX; MAX_POLY_VERTS];
        let mut neis = [NULL_INDEX; MAX_POLY_VERTS];
        for k in 0..o.len() {
            verts[k] = o[k];
            neis[k] = match owners[&edge(o, k)].as_slice() {
                [a, b] if *a as usize == i => *b,
                [a, b] if *b as usize == i => *a,
                _ => NULL_INDEX,
            };
        }
        out.extend(verts);
        out.extend(neis);
    }
    out
}
