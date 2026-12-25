//! An `ArrayMesh`'s text-serialized `_surfaces` → interchange surfaces. Each surface holds
//! Godot's GPU byte layout: `vertex_data` (positions, then normals and tangents; format version 1
//! interleaves them), `attribute_data` (colours, UVs, custom channels), `skin_data` (bones,
//! weights) and `index_data`. Normals and tangents are octahedral; compressed surfaces (4.2+)
//! quantize positions to the `aabb`, UVs to `uv_scale` and fold the tangent into an axis and an
//! angle. Godot's front faces are clockwise; triangles come out counter-clockwise.

use concordia_interchange::IxMeshSurface;

use crate::text::GodotVariant;

const FORMAT_VERTEX: u64 = 1;
const FORMAT_NORMAL: u64 = 1 << 1;
const FORMAT_TANGENT: u64 = 1 << 2;
const FORMAT_COLOR: u64 = 1 << 3;
const FORMAT_TEX_UV: u64 = 1 << 4;
const FORMAT_TEX_UV2: u64 = 1 << 5;
const FORMAT_CUSTOM0: u64 = 1 << 6;
const FORMAT_BONES: u64 = 1 << 10;
const FORMAT_WEIGHTS: u64 = 1 << 11;
const FORMAT_INDEX: u64 = 1 << 12;
const CUSTOM_SHIFT: u64 = 13;
const CUSTOM_BITS: u64 = 3;
const FLAG_2D_VERTICES: u64 = 1 << 25;
const FLAG_8_BONE_WEIGHTS: u64 = 1 << 27;
const FLAG_EMPTY_VERTEX_ARRAY: u64 = 1 << 28;
const FLAG_COMPRESS: u64 = 1 << 29;
const VERSION_SHIFT: u64 = 35;
const PRIMITIVE_TRIANGLES: i64 = 3;
const PRIMITIVE_TRIANGLE_STRIP: i64 = 4;
/// The most vertices or indices one surface may declare.
const MAX_COUNT: i64 = 1 << 26;

/// Why a surface can't be read.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SurfaceError {
    /// A required key is missing or has the wrong type.
    #[error("{0} is missing or not of the expected type")]
    Missing(&'static str),
    /// A count is negative or too large.
    #[error("{key} {value} is out of range")]
    Count {
        /// The key.
        key: &'static str,
        /// Its value.
        value: i64,
    },
    /// The format version is newer than this importer knows.
    #[error("surface format version {0} is unknown (versions 1 and 2, Godot 4.0–4.7, are read)")]
    Version(u64),
    /// No triangles to draw.
    #[error("primitive type {0} draws points or lines; only triangles are imported")]
    Primitive(i64),
    /// The surface has no vertex array.
    #[error("the surface has no vertex array (ARRAY_FLAG_USES_EMPTY_VERTEX_ARRAY)")]
    NoVertices,
    /// A byte array is shorter than the format needs.
    #[error("{what} holds {have} bytes; the format needs {need}")]
    Short {
        /// The array.
        what: &'static str,
        /// Its length.
        have: usize,
        /// What the format needs.
        need: usize,
    },
    /// The surface has no bounds; Godot refuses such a surface (M21 21.122).
    #[error("the surface has no aabb; Godot refuses such a surface and draws nothing for it")]
    NoBounds,
    /// An index points past the vertices.
    #[error("index {index} is past the surface's {count} vertices")]
    Index {
        /// The index.
        index: u32,
        /// The vertex count.
        count: usize,
    },
}

/// What the importer drops or approximates in a surface it reads.
#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceNote {
    /// Dropped (true) or approximated.
    pub dropped: bool,
    /// The `_surfaces` key it is about.
    pub feature: &'static str,
    /// Why.
    pub message: String,
}

/// One decoded surface.
#[derive(Debug, Clone, PartialEq)]
pub struct Decoded<'a> {
    /// Its arrays.
    pub surface: IxMeshSurface,
    /// Its `material` value, if any.
    pub material: Option<&'a GodotVariant>,
    /// What was dropped or approximated.
    pub notes: Vec<SurfaceNote>,
}

/// Every surface of an `_surfaces` array, each read or refused on its own.
pub fn decode_surfaces(value: &GodotVariant) -> Vec<Result<Decoded<'_>, SurfaceError>> {
    let items = match value {
        GodotVariant::Array(items) | GodotVariant::TypedArray { items, .. } => items.as_slice(),
        _ => return vec![Err(SurfaceError::Missing("_surfaces"))],
    };
    items.iter().map(decode_surface).collect()
}

/// A surface dictionary's values by key.
struct Dict<'a>(&'a [(GodotVariant, GodotVariant)]);

impl<'a> Dict<'a> {
    fn get(&self, key: &str) -> Option<&'a GodotVariant> {
        self.0
            .iter()
            .rev()
            .find(|(k, _)| k.as_str() == Some(key))
            .map(|(_, v)| v)
    }

    fn bytes(&self, key: &'static str) -> Result<&'a [u8], SurfaceError> {
        match self.get(key) {
            Some(GodotVariant::PackedByteArray(b)) => Ok(b),
            None => Ok(&[]),
            Some(_) => Err(SurfaceError::Missing(key)),
        }
    }

    fn count(&self, key: &'static str) -> Result<usize, SurfaceError> {
        let value = self
            .get(key)
            .and_then(GodotVariant::as_int)
            .ok_or(SurfaceError::Missing(key))?;
        match (0..=MAX_COUNT).contains(&value) {
            true => Ok(value as usize),
            false => Err(SurfaceError::Count { key, value }),
        }
    }
}

fn decode_surface(value: &GodotVariant) -> Result<Decoded<'_>, SurfaceError> {
    let entries = match value {
        GodotVariant::Dictionary(e) => e.as_slice(),
        GodotVariant::TypedDictionary { entries, .. } => entries.as_slice(),
        _ => return Err(SurfaceError::Missing("surface dictionary")),
    };
    let d = Dict(entries);
    let format = d
        .get("format")
        .and_then(GodotVariant::as_int)
        .ok_or(SurfaceError::Missing("format"))? as u64;
    let layout = Layout::new(format)?;
    let count = d.count("vertex_count")?;
    if count == 0 {
        return Err(SurfaceError::Count {
            key: "vertex_count",
            value: 0,
        });
    }
    let mut notes = layout.notes();
    let mut surface = layout.read(&d, count)?;
    surface.indices = triangles(&d, &layout, count)?;
    // Godot drew coarser levels with distance: the engine builds its own (21.89, ADR-0525).
    surface.generate_lods = matches!(d.get("lods"), Some(GodotVariant::Array(l)) if !l.is_empty());
    notes.extend(extras(&d));
    if !matches!(d.get("aabb"), Some(GodotVariant::Aabb(_))) {
        return Err(SurfaceError::NoBounds);
    }
    Ok(Decoded {
        surface,
        material: d
            .get("material")
            .filter(|m| !matches!(m, GodotVariant::Nil)),
        notes,
    })
}

/// The triangle list, counter-clockwise.
fn triangles(d: &Dict<'_>, layout: &Layout, count: usize) -> Result<Vec<u32>, SurfaceError> {
    let primitive = d
        .get("primitive")
        .and_then(GodotVariant::as_int)
        .ok_or(SurfaceError::Missing("primitive"))?;
    let order = match layout.format & FORMAT_INDEX {
        0 => (0..count as u32).collect(),
        _ => indices(d, count)?,
    };
    let mut tris = match primitive {
        PRIMITIVE_TRIANGLES => order[..order.len() - order.len() % 3].to_vec(),
        PRIMITIVE_TRIANGLE_STRIP => strip(&order),
        other => return Err(SurfaceError::Primitive(other)),
    };
    for t in tris.as_chunks_mut::<3>().0 {
        t.swap(1, 2);
    }
    Ok(tris)
}

/// A strip as a list (every other triangle turned so all wind alike).
fn strip(order: &[u32]) -> Vec<u32> {
    order
        .windows(3)
        .enumerate()
        .flat_map(|(i, w)| match i % 2 {
            0 => [w[0], w[1], w[2]],
            _ => [w[1], w[0], w[2]],
        })
        .collect()
}

/// `index_data`: 16-bit when the surface has at most 65536 vertices, else 32-bit.
fn indices(d: &Dict<'_>, count: usize) -> Result<Vec<u32>, SurfaceError> {
    let n = d.count("index_count")?;
    let data = d.bytes("index_data")?;
    let size = if count <= 1 << 16 { 2 } else { 4 };
    check_len("index_data", data, n * size)?;
    let out: Vec<u32> = data[..n * size]
        .chunks_exact(size)
        .map(|c| match size {
            2 => u32::from(u16::from_le_bytes([c[0], c[1]])),
            _ => u32::from_le_bytes([c[0], c[1], c[2], c[3]]),
        })
        .collect();
    match out.iter().find(|&&i| i as usize >= count) {
        Some(&index) => Err(SurfaceError::Index { index, count }),
        None => Ok(out),
    }
}

fn check_len(what: &'static str, data: &[u8], need: usize) -> Result<(), SurfaceError> {
    match data.len() >= need {
        true => Ok(()),
        false => Err(SurfaceError::Short {
            what,
            have: data.len(),
            need,
        }),
    }
}

/// Keys a surface may carry that the engine has no place for.
fn extras(d: &Dict<'_>) -> Vec<SurfaceNote> {
    let mut notes = Vec::new();
    if matches!(d.get("blend_shapes"), Some(GodotVariant::PackedByteArray(b)) if !b.is_empty()) {
        notes.push(SurfaceNote {
            dropped: true,
            feature: "blend_shapes",
            message: "blend shapes are not imported; the mesh draws its base shape".to_owned(),
        });
    }
    notes
}

/// Where each attribute sits in the surface's byte streams.
struct Layout {
    format: u64,
    version: u64,
    position: usize,
    normal: Option<usize>,
    tangent: Option<usize>,
    normal_stride: usize,
    color: Option<usize>,
    uv: Option<usize>,
    uv2: Option<usize>,
    attribute_stride: usize,
    bone_count: usize,
    skin_stride: usize,
    custom: usize,
}

impl Layout {
    fn new(format: u64) -> Result<Self, SurfaceError> {
        let version = (format >> VERSION_SHIFT) & 0xFF;
        if version > 1 {
            return Err(SurfaceError::Version(version + 1));
        }
        if format & FLAG_EMPTY_VERTEX_ARRAY != 0 || format & FORMAT_VERTEX == 0 {
            return Err(SurfaceError::NoVertices);
        }
        let compressed = format & FLAG_COMPRESS != 0;
        let has = |flag: u64| format & flag != 0;
        let position = match (has(FLAG_2D_VERTICES), compressed) {
            (true, _) | (false, true) => 8,
            (false, false) => 12,
        };
        let mut stride = 0;
        let mut slot = |present: bool, size: usize| {
            present.then(|| {
                stride += size;
                stride - size
            })
        };
        let normal = slot(has(FORMAT_NORMAL), 4);
        let tangent = slot(has(FORMAT_TANGENT) && !compressed, 4);
        let normal_stride = stride;
        let uv_size = if compressed { 4 } else { 8 };
        let mut stride = 0;
        let mut slot = |present: bool, size: usize| {
            present.then(|| {
                stride += size;
                stride - size
            })
        };
        let color = slot(has(FORMAT_COLOR), 4);
        let uv = slot(has(FORMAT_TEX_UV), uv_size);
        let uv2 = slot(has(FORMAT_TEX_UV2), uv_size);
        let custom: usize = (0..4).map(|k| custom_size(format, k)).sum();
        let bone_count = if has(FLAG_8_BONE_WEIGHTS) { 8 } else { 4 };
        let skin_stride = [FORMAT_BONES, FORMAT_WEIGHTS]
            .iter()
            .filter(|f| has(**f))
            .count()
            * 2
            * bone_count;
        Ok(Self {
            format,
            version,
            position,
            normal,
            tangent,
            normal_stride,
            color,
            uv,
            uv2,
            attribute_stride: stride + custom,
            bone_count,
            skin_stride,
            custom,
        })
    }

    fn has(&self, flag: u64) -> bool {
        self.format & flag != 0
    }

    fn compressed(&self) -> bool {
        self.has(FLAG_COMPRESS)
    }

    /// What the layout itself loses.
    fn notes(&self) -> Vec<SurfaceNote> {
        let mut notes = Vec::new();
        if self.custom > 0 {
            notes.push(SurfaceNote {
                dropped: true,
                feature: "custom",
                message: "custom vertex channels (CUSTOM0–3) are not imported".to_owned(),
            });
        }
        if self.has(FORMAT_BONES) && self.bone_count == 8 {
            notes.push(SurfaceNote {
                dropped: false,
                feature: "skin_data",
                message: "eight bone weights per vertex are cut to the four largest".to_owned(),
            });
        }
        notes
    }

    /// The vertex streams: positions, then normals and tangents (interleaved in version 1,
    /// whose stride is the data's length over the count, as Godot reads it).
    fn vertex_streams(&self, count: usize, len: usize) -> (Stream, Stream) {
        match self.version {
            0 => {
                let stride = (len / count.max(1)).max(self.position + self.normal_stride);
                (Stream::new(0, stride), Stream::new(self.position, stride))
            }
            _ => (
                Stream::new(0, self.position),
                Stream::new(self.position * count, self.normal_stride),
            ),
        }
    }

    /// Every attribute of `count` vertices.
    fn read(&self, d: &Dict<'_>, count: usize) -> Result<IxMeshSurface, SurfaceError> {
        let vertex = d.bytes("vertex_data")?;
        check_len(
            "vertex_data",
            vertex,
            count * (self.position + self.normal_stride),
        )?;
        let attributes = d.bytes("attribute_data")?;
        check_len("attribute_data", attributes, count * self.attribute_stride)?;
        let skin = d.bytes("skin_data")?;
        check_len("skin_data", skin, count * self.skin_stride)?;
        let (positions, normals) = self.vertex_streams(count, vertex.len());
        let mut out = IxMeshSurface::default();
        match self.compressed() && !self.has(FLAG_2D_VERTICES) {
            true => self.read_compressed(d, vertex, positions, normals, count, &mut out)?,
            false => self.read_plain(vertex, positions, normals, count, &mut out),
        }
        self.read_attributes(d, attributes, count, &mut out);
        self.read_skin(skin, count, &mut out);
        Ok(out)
    }

    fn read_plain(&self, data: &[u8], p: Stream, n: Stream, count: usize, out: &mut IxMeshSurface) {
        let two_d = self.has(FLAG_2D_VERTICES);
        out.positions = (0..count)
            .map(|i| {
                let at = p.at(i);
                let z = if two_d { 0.0 } else { f32_at(data, at + 8) };
                [f32_at(data, at), f32_at(data, at + 4), z]
            })
            .collect();
        if let Some(o) = self.normal {
            out.normals = (0..count)
                .map(|i| oct_decode(oct_at(data, n.at(i) + o)))
                .collect();
        }
        if let Some(o) = self.tangent {
            out.tangents = (0..count)
                .map(|i| tangent_decode(oct_at(data, n.at(i) + o)))
                .collect();
        }
    }

    /// Positions quantized to the AABB; with normals, the normal slot holds the TBN rotation's
    /// axis and the position's fourth value its angle and the bitangent sign.
    fn read_compressed(
        &self,
        d: &Dict<'_>,
        data: &[u8],
        p: Stream,
        n: Stream,
        count: usize,
        out: &mut IxMeshSurface,
    ) -> Result<(), SurfaceError> {
        let Some(GodotVariant::Aabb(aabb)) = d.get("aabb") else {
            return Err(SurfaceError::Missing("aabb"));
        };
        let aabb = aabb.map(|v| v as f32);
        out.positions = (0..count)
            .map(|i| {
                let at = p.at(i);
                std::array::from_fn(|k| aabb[k] + aabb[k + 3] * unorm16(data, at + 2 * k))
            })
            .collect();
        let Some(o) = self.normal else {
            return Ok(());
        };
        let mut tangents = Vec::with_capacity(count);
        out.normals = (0..count)
            .map(|i| {
                let axis = oct_decode(oct_at(data, n.at(i) + o));
                let angle = unorm16(data, p.at(i) + 6);
                let (normal, tangent) = tbn_from_axis_angle(axis, angle);
                tangents.push(tangent);
                normal
            })
            .collect();
        if self.has(FORMAT_TANGENT) {
            out.tangents = tangents;
        }
        Ok(())
    }

    fn read_attributes(&self, d: &Dict<'_>, data: &[u8], count: usize, out: &mut IxMeshSurface) {
        let s = Stream::new(0, self.attribute_stride);
        if let Some(o) = self.color {
            out.colors = (0..count)
                .map(|i| std::array::from_fn(|k| f32::from(data[s.at(i) + o + k]) / 255.0))
                .collect();
        }
        let scale = match d.get("uv_scale") {
            Some(GodotVariant::Vector4(v)) => v.map(|c| c as f32),
            _ => [0.0; 4],
        };
        let uv = |o: usize, sx: f32, sy: f32| -> Vec<[f32; 2]> {
            (0..count)
                .map(|i| match self.compressed() {
                    false => [f32_at(data, s.at(i) + o), f32_at(data, s.at(i) + o + 4)],
                    true => {
                        let q = [unorm16(data, s.at(i) + o), unorm16(data, s.at(i) + o + 2)];
                        match sx == 0.0 && sy == 0.0 {
                            true => q,
                            false => [(q[0] - 0.5) * sx, (q[1] - 0.5) * sy],
                        }
                    }
                })
                .collect()
        };
        if let Some(o) = self.uv {
            out.uv0 = uv(o, scale[0], scale[1]);
        }
        if let Some(o) = self.uv2 {
            out.uv1 = uv(o, scale[2], scale[3]);
        }
    }

    /// Bones and weights, the four heaviest kept (renormalized when eight are cut).
    fn read_skin(&self, data: &[u8], count: usize, out: &mut IxMeshSurface) {
        if !(self.has(FORMAT_BONES) && self.has(FORMAT_WEIGHTS)) {
            return;
        }
        let bc = self.bone_count;
        for i in 0..count {
            let at = i * self.skin_stride;
            let mut pairs: Vec<(u16, f32)> = (0..bc)
                .map(|k| {
                    let b = u16::from_le_bytes([data[at + 2 * k], data[at + 2 * k + 1]]);
                    (b, unorm16(data, at + 2 * bc + 2 * k))
                })
                .collect();
            pairs.sort_by(|a, b| b.1.total_cmp(&a.1));
            pairs.truncate(4);
            let total: f32 = pairs.iter().map(|p| p.1).sum();
            let norm = if total > 0.0 { 1.0 / total } else { 0.0 };
            out.joints.push(std::array::from_fn(|k| pairs[k].0));
            out.weights.push(std::array::from_fn(|k| pairs[k].1 * norm));
        }
    }
}

/// Bytes per vertex of custom channel `k`, by its format bits.
fn custom_size(format: u64, k: u64) -> usize {
    if format & (FORMAT_CUSTOM0 << k) == 0 {
        return 0;
    }
    match (format >> (CUSTOM_SHIFT + CUSTOM_BITS * k)) & 7 {
        0..=2 | 4 => 4,
        3 | 5 => 8,
        6 => 12,
        _ => 16,
    }
}

/// One attribute stream: element `i` starts at `base + i × stride`.
#[derive(Clone, Copy)]
struct Stream {
    base: usize,
    stride: usize,
}

impl Stream {
    fn new(base: usize, stride: usize) -> Self {
        Self { base, stride }
    }

    fn at(self, i: usize) -> usize {
        self.base + i * self.stride
    }
}

fn f32_at(data: &[u8], at: usize) -> f32 {
    f32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

fn unorm16(data: &[u8], at: usize) -> f32 {
    f32::from(u16::from_le_bytes([data[at], data[at + 1]])) / 65535.0
}

/// Two 16-bit octahedral coordinates in 0..1.
fn oct_at(data: &[u8], at: usize) -> [f32; 2] {
    [unorm16(data, at), unorm16(data, at + 2)]
}

/// An octahedral-encoded unit vector.
pub fn oct_decode(o: [f32; 2]) -> [f32; 3] {
    let (x, y) = (o[0] * 2.0 - 1.0, o[1] * 2.0 - 1.0);
    let z = 1.0 - x.abs() - y.abs();
    let t = (-z).clamp(0.0, 1.0);
    let x = if x >= 0.0 { x - t } else { x + t };
    let y = if y >= 0.0 { y - t } else { y + t };
    normalize([x, y, z])
}

/// A tangent whose second coordinate also holds the bitangent sign.
fn tangent_decode(o: [f32; 2]) -> [f32; 4] {
    let y = o[1] * 2.0 - 1.0;
    let sign = if y >= 0.0 { 1.0 } else { -1.0 };
    let [x, y, z] = oct_decode([o[0], y.abs()]);
    [x, y, z, sign]
}

/// The normal and tangent of a compressed vertex: rows 2 and 0 of the rotation by `angle`
/// (0..1: the bitangent sign below or above one half) about `axis`.
fn tbn_from_axis_angle(axis: [f32; 3], packed: f32) -> ([f32; 3], [f32; 4]) {
    let sign = if packed > 0.5 { 1.0 } else { -1.0 };
    let angle = (packed * 2.0 - 1.0).abs() * std::f32::consts::PI;
    let (s, c) = angle.sin_cos();
    let [x, y, z] = axis;
    let t = 1.0 - c;
    let tangent = [c + x * x * t, x * y * t - z * s, x * z * t + y * s];
    let normal = [x * z * t - y * s, y * z * t + x * s, c + z * z * t];
    (normal, [tangent[0], tangent[1], tangent[2], sign])
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    match len > 0.0 {
        true => v.map(|c| c / len),
        false => [0.0, 1.0, 0.0],
    }
}
