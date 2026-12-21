//! Raw-grid terrains (since 1.5) to engine parts: the terrain's triangles as its collider, child
//! entities drawing 32-quad chunk meshes (generated GLBs), and a `terrain_splat4` material: up
//! to four layer slabs blended by chained `Horizontal` nodes whose mix maps are generated from
//! the weightmaps. PNG heightmaps are not lowered (reported by entity lowering).

use std::collections::BTreeMap;

use concordia_assets::{
    AssetRef, Material, MaterialNode, MeshData, Slab, TextureUv, UvSet, write_material,
};
use concordia_core::id::AssetId;
use concordia_import_model::TextureUsage;
use glam::DVec3;

use super::assets::{Assets, slot_uv};
use super::ctx::{Ctx, entry, source};
use super::meshes::{GLB_MESH, glb_bytes};
use super::names::unique_slugs;
use super::{PlannedAsset, PlannedContent, PlannedFile};
use crate::id::IxId;
use crate::model::{
    IxCollider, IxComponent, IxCoordSys, IxDocument, IxMeshRef, IxNode, IxShape, IxTerrain,
    IxTerrainLayer, IxTrs,
};
use crate::normalize::default_terrain_axes;
use crate::report::{ReportCategory, Severity, SourceRef};

/// Quads per chunk side.
const CHUNK: u32 = 32;
/// Layers a splat material blends.
const MAX_LAYERS: usize = 4;

/// A terrain expanded in the document, waiting for its material (which needs the textures).
pub(crate) struct Pending {
    /// The terrain's node id.
    node: String,
    /// Its file stem.
    slug: String,
    /// Its paint layers (at most four).
    layers: Vec<IxTerrainLayer>,
    /// The mix maps (one per layer after the first): `columns × rows` bytes.
    mixes: Vec<Vec<u8>>,
    grid: (u32, u32),
    size: [f64; 2],
    /// Its material id.
    material: IxId,
}

/// What expansion produced: chunk files, and terrains waiting for their material.
pub(crate) struct Expanded {
    pub files: Vec<PlannedFile>,
    pub pending: Vec<Pending>,
}

/// A grid read from the source: heights in document units, and layer weights.
struct Grid {
    columns: u32,
    rows: u32,
    heights: Vec<f64>,
    weights: Vec<Option<Vec<u8>>>,
}

/// Replaces every raw-grid terrain in the document's scenes by its collider and chunk nodes,
/// and plans the chunk meshes; generated meshes are registered with `assets`.
pub(crate) fn expand(doc: &mut IxDocument, assets: &mut Assets<'_>, ctx: &mut Ctx<'_>) -> Expanded {
    let mut out = Expanded {
        files: Vec::new(),
        pending: Vec::new(),
    };
    let paths: BTreeMap<String, String> = doc
        .assets
        .iter()
        .map(|a| (a.id.as_str().to_owned(), a.path.clone()))
        .collect();
    let mut found = Vec::new();
    for (s, scene) in doc.scenes.iter().enumerate() {
        for (n, node) in scene.nodes.iter().enumerate() {
            for (c, comp) in node.components.iter().enumerate() {
                if let IxComponent::Terrain(t) = comp
                    && t.grid.is_some()
                {
                    found.push((s, n, c, node.name.clone()));
                }
            }
        }
    }
    let slugs = unique_slugs(found.iter().map(|f| f.3.as_str()));
    for ((s, n, c, _), slug) in found.into_iter().zip(slugs) {
        let scene = &mut doc.scenes[s];
        let node = &scene.nodes[n];
        let IxComponent::Terrain(t) = &node.components[c] else {
            continue;
        };
        let at = source(
            scene.id.as_str(),
            node.id.as_str(),
            &format!("components[{c}]"),
        );
        let grid = match read_grid(t, &paths, ctx) {
            Ok(g) => g,
            Err(why) => {
                ctx.report(entry(
                    Severity::Dropped,
                    ReportCategory::Terrain,
                    at,
                    "terrain_grid",
                    format!("the terrain's maps can't be read: {why}"),
                ));
                continue;
            }
        };
        let t = t.clone();
        assets.consume(t.heightmap.as_str());
        for w in t.layers.iter().filter_map(|l| l.weightmap.as_ref()) {
            assets.consume(w.as_str());
        }
        let node_id = node.id.as_str().to_owned();
        let built = Built::new(&t, &grid);
        let material = IxId::new(format!("{node_id}#terrain_splat4"));
        let mut chunks = Vec::new();
        for (cx, cz, mesh) in built.chunks() {
            let gen_id = format!("{node_id}#terrain/{cx}_{cz}");
            let path = format!("{}/terrain/{slug}/chunk_{cx}_{cz}.glb", ctx.opts.dest);
            match glb_file(&gen_id, path, &mesh, assets, ctx) {
                Ok(file) => out.files.push(file),
                Err(why) => {
                    ctx.report(entry(
                        Severity::Dropped,
                        ReportCategory::Terrain,
                        at.clone(),
                        "terrain_chunk",
                        format!("chunk {cx},{cz} can't be written: {why}"),
                    ));
                    continue;
                }
            }
            chunks.push(chunk_node(&node_id, &gen_id, cx, cz, &material));
        }
        let (layers, mixes) = splat_layers(&t, &grid, &at, ctx);
        out.pending.push(Pending {
            node: node_id,
            slug,
            layers,
            mixes,
            grid: (grid.columns, grid.rows),
            size: t.size,
            material,
        });
        let scene = &mut doc.scenes[s];
        scene.nodes[n].components[c] = IxComponent::Collider(IxCollider {
            shape: IxShape::Triangles {
                vertices: built.positions,
                indices: built.triangles,
            },
            offset: [0.0; 3],
            is_sensor: false,
            material: None,
            rotation: crate::model::IDENTITY_ROTATION,
        });
        scene.nodes.extend(chunks);
    }
    out
}

/// Reads the heightmap and weightmaps a terrain names.
fn read_grid(
    t: &IxTerrain,
    paths: &BTreeMap<String, String>,
    ctx: &Ctx<'_>,
) -> Result<Grid, String> {
    let g = t.grid.ok_or("the terrain has no raw grid")?;
    if g.columns < 2 || g.rows < 2 {
        return Err(format!("a {}×{} grid has no quads", g.columns, g.rows));
    }
    if !(t.size.iter().all(|s| s.is_finite() && *s > 0.0)
        && t.height_scale.is_finite()
        && t.height_base.is_finite())
    {
        return Err(format!(
            "size {:?}, height {}..{} must be finite with a positive size",
            t.size, t.height_base, t.height_scale
        ));
    }
    let count = g.columns as usize * g.rows as usize;
    let read = |id: &IxId, bytes_per: usize| -> Result<Vec<u8>, String> {
        let path = paths
            .get(id.as_str())
            .ok_or_else(|| format!("map {id} is not a document asset"))?;
        let bytes =
            std::fs::read(ctx.opts.source_root.join(path)).map_err(|e| format!("{path}: {e}"))?;
        match bytes.len() == count * bytes_per {
            true => Ok(bytes),
            false => Err(format!(
                "{path} has {} bytes; a {}×{} grid needs {}",
                bytes.len(),
                g.columns,
                g.rows,
                count * bytes_per
            )),
        }
    };
    let raw = read(&t.heightmap, 2)?;
    let span = t.height_scale - t.height_base;
    let heights = raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| t.height_base + span * f64::from(u16::from_le_bytes(*c)) / 65535.0)
        .collect();
    let weights = t
        .layers
        .iter()
        .map(|l| l.weightmap.as_ref().map(|w| read(w, 1)).transpose())
        .collect::<Result<_, _>>()?;
    Ok(Grid {
        columns: g.columns,
        rows: g.rows,
        heights,
        weights,
    })
}

/// The terrain's vertices (local, document units) and triangles facing up.
struct Built {
    columns: u32,
    rows: u32,
    positions: Vec<[f64; 3]>,
    normals: Vec<DVec3>,
    tangent: DVec3,
    triangles: Vec<[u32; 3]>,
    flip: bool,
}

impl Built {
    fn new(t: &IxTerrain, g: &Grid) -> Self {
        let [a, b] = t
            .axes
            .unwrap_or_else(|| default_terrain_axes(&IxCoordSys::ENGINE))
            .map(|a| DVec3::from_array(a.vector()));
        let (cols, rows) = (g.columns, g.rows);
        let dx = t.size[0] / f64::from(cols - 1);
        let dz = t.size[1] / f64::from(rows - 1);
        let at = |i: u32, j: u32| -> DVec3 {
            let h = g.heights[(j * cols + i) as usize];
            a * f64::from(i) * dx + b * f64::from(j) * dz + DVec3::Y * h
        };
        let positions: Vec<[f64; 3]> = (0..rows)
            .flat_map(|j| (0..cols).map(move |i| (i, j)))
            .map(|(i, j)| at(i, j).to_array())
            .collect();
        let flip = a.cross(b).y < 0.0;
        let normals = (0..rows)
            .flat_map(|j| (0..cols).map(move |i| (i, j)))
            .map(|(i, j)| {
                let du = at((i + 1).min(cols - 1), j) - at(i.saturating_sub(1), j);
                let dv = at(i, (j + 1).min(rows - 1)) - at(i, j.saturating_sub(1));
                let n = du.cross(dv).normalize_or(DVec3::Y);
                if flip { -n } else { n }
            })
            .collect();
        let mut built = Self {
            columns: cols,
            rows,
            positions,
            normals,
            tangent: a,
            triangles: Vec::new(),
            flip,
        };
        built.triangles = built.quads(0..cols - 1, 0..rows - 1, |i, j| j * cols + i);
        built
    }

    /// Two triangles per quad in the ranges, facing up, with `index` naming vertices.
    fn quads(
        &self,
        is: std::ops::Range<u32>,
        js: std::ops::Range<u32>,
        index: impl Fn(u32, u32) -> u32,
    ) -> Vec<[u32; 3]> {
        let mut out = Vec::new();
        for j in js {
            for i in is.clone() {
                let (p00, p10) = (index(i, j), index(i + 1, j));
                let (p01, p11) = (index(i, j + 1), index(i + 1, j + 1));
                for mut t in [[p00, p10, p01], [p10, p11, p01]] {
                    if self.flip {
                        t.swap(1, 2);
                    }
                    out.push(t);
                }
            }
        }
        out
    }

    /// The tangents' bitangent sign (MikkTSpace's): V runs along the second axis, so it flips
    /// with the winding.
    fn handedness(&self) -> f32 {
        match self.flip {
            true => 1.0,
            false => -1.0,
        }
    }

    /// Chunk meshes, `CHUNK` quads a side, with UVs over the whole terrain.
    fn chunks(&self) -> Vec<(u32, u32, MeshData)> {
        let (qx, qz) = (self.columns - 1, self.rows - 1);
        let mut out = Vec::new();
        for cz in 0..qz.div_ceil(CHUNK) {
            for cx in 0..qx.div_ceil(CHUNK) {
                let i0 = cx * CHUNK;
                let j0 = cz * CHUNK;
                let i1 = (i0 + CHUNK).min(qx);
                let j1 = (j0 + CHUNK).min(qz);
                out.push((cx, cz, self.chunk(i0..i1 + 1, j0..j1 + 1)));
            }
        }
        out
    }

    fn chunk(&self, is: std::ops::Range<u32>, js: std::ops::Range<u32>) -> MeshData {
        let width = is.end - is.start;
        let mut mesh = MeshData::default();
        for j in js.clone() {
            for i in is.clone() {
                let k = (j * self.columns + i) as usize;
                let n = self.normals[k];
                let t = (self.tangent - n * n.dot(self.tangent)).normalize_or(DVec3::X);
                mesh.positions.push(self.positions[k].map(|v| v as f32));
                mesh.normals.push(n.as_vec3().to_array());
                mesh.tangents
                    .push([t.x as f32, t.y as f32, t.z as f32, self.handedness()]);
                mesh.uv0.push([
                    i as f32 / (self.columns - 1) as f32,
                    j as f32 / (self.rows - 1) as f32,
                ]);
            }
        }
        let tris = self.quads(0..width - 1, 0..js.end - js.start - 1, |i, j| j * width + i);
        mesh.indices = tris.into_iter().flatten().collect();
        mesh.aabb = MeshData::compute_aabb(&mesh.positions);
        mesh
    }
}

/// A generated GLB as a planned asset file, registered with `assets`.
fn glb_file(
    gen_id: &str,
    path: String,
    mesh: &MeshData,
    assets: &mut Assets<'_>,
    ctx: &Ctx<'_>,
) -> Result<PlannedFile, String> {
    let bytes = glb_bytes(mesh)?;
    let id = ctx
        .id::<AssetId>("asset", gen_id)
        .map_err(|e| e.to_string())?;
    assets.add_generated(gen_id);
    Ok(PlannedFile {
        path,
        content: PlannedContent::Bytes(bytes),
        asset: Some(PlannedAsset { id, settings: None }),
        origin: Some(gen_id.to_owned()),
    })
}

/// A child entity drawing one chunk.
fn chunk_node(node: &str, gen_id: &str, cx: u32, cz: u32, material: &IxId) -> IxNode {
    IxNode {
        id: IxId::new(format!("{node}#terrain/{cx}_{cz}")),
        name: format!("terrain_chunk_{cx}_{cz}"),
        parent: Some(IxId::new(node)),
        transform: IxTrs::IDENTITY,
        active: true,
        visible: true,
        tags: Vec::new(),
        layer: None,
        collision: None,
        pickable: true,
        components: vec![IxComponent::MeshRenderer {
            mesh: IxMeshRef {
                asset: IxId::new(gen_id),
                sub_path: GLB_MESH.to_owned(),
            },
            materials: vec![material.clone()],
            cast_shadows: true,
        }],
        prefab_instance: None,
        instance_of: Vec::new(),
    }
}

/// The layers a splat blends (extras reported) and their cumulative mix maps: layer k shows
/// where its weight is the largest share of layers 0..=k, so chained mixes give each layer its
/// normalized weight.
fn splat_layers(
    t: &IxTerrain,
    g: &Grid,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> (Vec<IxTerrainLayer>, Vec<Vec<u8>>) {
    if t.layers.len() > MAX_LAYERS {
        ctx.report(entry(
            Severity::Approximated,
            ReportCategory::Terrain,
            at.clone(),
            "terrain_layers",
            format!(
                "a terrain_splat4 material blends {MAX_LAYERS} layers; layers past the first \
                 {MAX_LAYERS} of {} are not drawn",
                t.layers.len()
            ),
        ));
    }
    let layers: Vec<IxTerrainLayer> = t.layers.iter().take(MAX_LAYERS).cloned().collect();
    let count = (g.columns * g.rows) as usize;
    let weight = |k: usize, p: usize| -> f64 {
        match g.weights.get(k).and_then(Option::as_ref) {
            Some(w) => f64::from(w[p]),
            None if k == 0 => 255.0,
            None => 0.0,
        }
    };
    let mixes = (1..layers.len())
        .map(|k| {
            (0..count)
                .map(|p| {
                    let total: f64 = (0..=k).map(|i| weight(i, p)).sum();
                    match total > 0.0 {
                        true => (255.0 * weight(k, p) / total).round() as u8,
                        false => 0,
                    }
                })
                .collect()
        })
        .collect();
    (layers, mixes)
}

/// Writes each pending terrain's mix maps and splat material, and adds the material ids.
pub(crate) fn materials(
    pending: &[Pending],
    assets: &mut Assets<'_>,
    ids: &mut BTreeMap<String, AssetRef>,
    ctx: &mut Ctx<'_>,
) -> Vec<PlannedFile> {
    let mut files = Vec::new();
    for p in pending {
        let at = source("", p.node.as_str(), "terrain");
        let mut mix_refs = Vec::new();
        for (k, mix) in p.mixes.iter().enumerate() {
            match mix_file(p, k + 1, mix, ctx) {
                Ok((file, r)) => {
                    files.push(file);
                    mix_refs.push(Some(r));
                }
                Err(why) => {
                    ctx.report(entry(
                        Severity::Dropped,
                        ReportCategory::Terrain,
                        at.clone(),
                        "terrain_mix",
                        format!(
                            "mix map {} can't be written ({why}); the layer is not drawn",
                            k + 1
                        ),
                    ));
                    mix_refs.push(None);
                }
            }
        }
        let material = splat_material(p, &mix_refs, assets, ctx);
        let Ok(id) = ctx.id::<AssetId>("material", p.material.as_str()) else {
            continue;
        };
        match write_material(&material) {
            Ok(text) => files.push(PlannedFile {
                path: format!(
                    "{}/terrain/{}.terrain_splat4.material.ron",
                    ctx.opts.dest, p.slug
                ),
                content: PlannedContent::Text(text),
                asset: Some(PlannedAsset { id, settings: None }),
                origin: Some(p.material.as_str().to_owned()),
            }),
            Err(e) => {
                ctx.report(entry(
                    Severity::Blocked,
                    ReportCategory::Terrain,
                    at,
                    "terrain_material",
                    format!("the splat material is invalid: {e}"),
                ));
                continue;
            }
        }
        ids.insert(
            p.material.as_str().to_owned(),
            AssetRef::Asset { id, sub: None },
        );
    }
    files
}

/// One mix map as a linear PNG asset, with the UVs that put its texel centres on the vertices.
fn mix_file(
    p: &Pending,
    k: usize,
    mix: &[u8],
    ctx: &Ctx<'_>,
) -> Result<(PlannedFile, (AssetRef, TextureUv)), String> {
    let (w, h) = p.grid;
    let rgba: Vec<u8> = mix.iter().flat_map(|&m| [m, m, m, 255]).collect();
    let bytes = concordia_gen::texture::png(w, h, &rgba).map_err(|e| e.to_string())?;
    let gen_id = format!("{}#terrain/mix_{k}", p.node);
    let id = ctx
        .id::<AssetId>("asset", &gen_id)
        .map_err(|e| e.to_string())?;
    let settings =
        serde_json::to_value(TextureUsage::Data.settings()).map_err(|e| e.to_string())?;
    let (fw, fh) = (w as f32, h as f32);
    let uv = TextureUv {
        filter: Default::default(),
        set: UvSet::Uv0,
        offset: [0.5 / fw, 0.5 / fh],
        rotation: 0.0,
        scale: [(fw - 1.0) / fw, (fh - 1.0) / fh],
    };
    let file = PlannedFile {
        path: format!("{}/terrain/{}/mix_{k}.png", ctx.opts.dest, p.slug),
        content: PlannedContent::Bytes(bytes),
        asset: Some(PlannedAsset {
            id,
            settings: Some(settings),
        }),
        origin: Some(p.material.as_str().to_owned()),
    };
    Ok((file, (AssetRef::Asset { id, sub: None }, uv)))
}

/// Layer slabs chained by `Horizontal` nodes: `mix_k = layer_k` over the blend of the ones below.
fn splat_material(
    p: &Pending,
    mixes: &[Option<(AssetRef, TextureUv)>],
    assets: &mut Assets<'_>,
    ctx: &mut Ctx<'_>,
) -> Material {
    let mut nodes = BTreeMap::new();
    for (k, layer) in p.layers.iter().enumerate() {
        nodes.insert(
            format!("layer_{k}"),
            MaterialNode::Slab(layer_slab(p, k, layer, assets, ctx)),
        );
    }
    if p.layers.is_empty() {
        nodes.insert("layer_0".into(), MaterialNode::Slab(Slab::default()));
    }
    let mut root = "layer_0".to_owned();
    for (k, mix) in mixes.iter().enumerate() {
        let Some((texture, uv)) = mix else {
            continue;
        };
        let name = format!("blend_{}", k + 1);
        nodes.insert(
            name.clone(),
            MaterialNode::Horizontal {
                a: root,
                b: format!("layer_{}", k + 1),
                mix: 1.0,
                mix_texture: Some(texture.clone()),
                mix_uv: *uv,
            },
        );
        root = name;
    }
    Material {
        nodes,
        root,
        ..Material::default()
    }
}

/// A layer's slab: its albedo tiled `size / tile_size` times over the terrain.
fn layer_slab(
    p: &Pending,
    k: usize,
    layer: &IxTerrainLayer,
    assets: &mut Assets<'_>,
    ctx: &mut Ctx<'_>,
) -> Slab {
    let mut slab = Slab {
        base_color: [1.0; 4],
        roughness: 1.0,
        ..Slab::default()
    };
    let at = source("", p.node.as_str(), &format!("layers[{k}]"));
    let tiles = std::array::from_fn::<f32, 2, _>(|i| match layer.tile_size[i] > 0.0 {
        true => (p.size[i] / layer.tile_size[i]) as f32,
        false => 1.0,
    });
    let mut slot = |r: &Option<crate::model::IxTextureRef>, usage| {
        let r = r.as_ref()?;
        let texture = assets.texture(ctx, &at, r, usage)?;
        let mut uv = slot_uv(ctx, &at, r);
        uv.scale = [uv.scale[0] * tiles[0], uv.scale[1] * tiles[1]];
        Some((texture, uv))
    };
    if let Some((t, uv)) = slot(&layer.albedo, TextureUsage::Color) {
        (slab.base_color_texture, slab.base_color_uv) = (Some(t), uv);
    } else {
        slab.base_color = [0.8, 0.8, 0.8, 1.0];
    }
    if let Some((t, uv)) = slot(&layer.normal, TextureUsage::Normal) {
        (slab.normal_texture, slab.normal_uv) = (Some(t), uv);
    }
    slab
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Axis, IxTerrainGrid};

    /// A 70 × 40 grid (69 × 39 quads: 3 × 2 chunks, the last ones short) of rolling heights.
    fn rolling(axes: [Axis; 2]) -> Built {
        let (columns, rows) = (70u32, 40u32);
        let t = IxTerrain {
            heightmap: IxId::new("h"),
            size: [138.0, 39.0],
            height_scale: 10.0,
            layers: Vec::new(),
            holes: None,
            grid: Some(IxTerrainGrid { columns, rows }),
            height_base: 0.0,
            axes: Some(axes),
        };
        let heights = (0..rows)
            .flat_map(|j| (0..columns).map(move |i| (i, j)))
            .map(|(i, j)| 3.0 * (f64::from(i) * 0.3).sin() + 2.0 * (f64::from(j) * 0.2).cos())
            .collect();
        let g = Grid {
            columns,
            rows,
            heights,
            weights: Vec::new(),
        };
        Built::new(&t, &g)
    }

    fn up(p: [DVec3; 3]) -> f64 {
        (p[1] - p[0]).cross(p[2] - p[0]).y
    }

    #[test]
    fn triangles_and_normals_face_up_whichever_way_the_axes_turn() {
        // X then Z turns clockwise seen from above (+Y); Z then X counter-clockwise.
        for axes in [[Axis::PosX, Axis::PosZ], [Axis::PosZ, Axis::PosX]] {
            let b = rolling(axes);
            let p = |i: u32| DVec3::from(b.positions[i as usize]);
            assert_eq!(b.triangles.len(), 2 * 69 * 39);
            for t in &b.triangles {
                assert!(
                    up(t.map(p)) > 0.0,
                    "{axes:?}: {t:?} winds clockwise from above"
                );
            }
            assert!(b.normals.iter().all(|n| n.y > 0.0), "{axes:?}");
            let chunks = b.chunks();
            assert_eq!(chunks.len(), 6);
            for (cx, cz, mesh) in &chunks {
                let q = |i: u32| DVec3::from(mesh.positions[i as usize].map(f64::from));
                for t in mesh.indices.as_chunks::<3>().0 {
                    assert!(up(t.map(q)) > 0.0, "{axes:?} chunk {cx},{cz}");
                }
                assert!(mesh.normals.iter().all(|n| n[1] > 0.0));
            }
        }
    }

    #[test]
    fn chunks_share_their_seams_and_cover_the_grid() {
        let b = rolling([Axis::PosX, Axis::PosZ]);
        let chunks = b.chunks();
        let mesh = |cx: u32, cz: u32| &chunks.iter().find(|c| (c.0, c.1) == (cx, cz)).unwrap().2;
        // Widths 33, 33, 6 vertices; heights 33, 8.
        let width = |cx: u32| if cx < 2 { 33 } else { 6 };
        let height = |cz: u32| if cz < 1 { 33 } else { 8 };
        for cz in 0..2 {
            for cx in 0..3 {
                let m = mesh(cx, cz);
                assert_eq!(m.positions.len(), width(cx) * height(cz), "{cx},{cz}");
                assert_eq!(m.indices.len(), 6 * (width(cx) - 1) * (height(cz) - 1));
            }
        }
        // The last column of chunk (0, 0) is the first of chunk (1, 0), row by row.
        let (a, c) = (mesh(0, 0), mesh(1, 0));
        for j in 0..33 {
            assert_eq!(a.positions[j * 33 + 32], c.positions[j * 33]);
            assert_eq!(a.normals[j * 33 + 32], c.normals[j * 33]);
        }
        // The last row of chunk (2, 0) is the first of chunk (2, 1).
        let (a, c) = (mesh(2, 0), mesh(2, 1));
        for i in 0..6 {
            assert_eq!(a.positions[32 * 6 + i], c.positions[i]);
        }
        // UVs run over the whole terrain.
        assert_eq!(mesh(2, 1).uv0.last(), Some(&[1.0, 1.0]));
    }

    #[test]
    fn chunk_tangents_match_mikktspace() {
        for axes in [[Axis::PosX, Axis::PosZ], [Axis::PosZ, Axis::PosX]] {
            for (cx, cz, mesh) in rolling(axes).chunks() {
                let mut mikk = mesh.clone();
                concordia_import_model::generate_tangents(&mut mikk).unwrap();
                for (k, (t, m)) in mesh.tangents.iter().zip(&mikk.tangents).enumerate() {
                    assert_eq!(
                        t[3], m[3],
                        "{axes:?} chunk {cx},{cz} vertex {k}: handedness"
                    );
                    let dot: f32 = (0..3).map(|i| t[i] * m[i]).sum();
                    assert!(
                        dot > 0.9,
                        "{axes:?} chunk {cx},{cz} vertex {k}: {t:?} vs {m:?}"
                    );
                }
            }
        }
    }
}
