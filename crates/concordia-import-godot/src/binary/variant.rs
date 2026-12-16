//! One binary `Variant` (a type tag, then its payload) into a `GodotVariant`.

use super::reader::Reader;
use super::{BinaryError, Tables};
use crate::text::{GodotVariant as V, MAX_DEPTH, ResourceRef};

// The binary format's own type tags (not `Variant::Type`).
const NIL: u32 = 1;
const BOOL: u32 = 2;
const INT: u32 = 3;
const FLOAT: u32 = 4;
const STRING: u32 = 5;
const VECTOR2: u32 = 10;
const RECT2: u32 = 11;
const VECTOR3: u32 = 12;
const PLANE: u32 = 13;
const QUATERNION: u32 = 14;
const AABB: u32 = 15;
const BASIS: u32 = 16;
const TRANSFORM3D: u32 = 17;
const TRANSFORM2D: u32 = 18;
const COLOR: u32 = 20;
const NODE_PATH: u32 = 22;
const RID: u32 = 23;
const OBJECT: u32 = 24;
const DICTIONARY: u32 = 26;
const ARRAY: u32 = 30;
const PACKED_BYTES: u32 = 31;
const PACKED_INT32: u32 = 32;
const PACKED_FLOAT32: u32 = 33;
const PACKED_STRING: u32 = 34;
const PACKED_VECTOR3: u32 = 35;
const PACKED_COLOR: u32 = 36;
const PACKED_VECTOR2: u32 = 37;
const INT64: u32 = 40;
const DOUBLE: u32 = 41;
const CALLABLE: u32 = 42;
const SIGNAL: u32 = 43;
const STRING_NAME: u32 = 44;
const VECTOR2I: u32 = 45;
const RECT2I: u32 = 46;
const VECTOR3I: u32 = 47;
const PACKED_INT64: u32 = 48;
const PACKED_FLOAT64: u32 = 49;
const VECTOR4: u32 = 50;
const VECTOR4I: u32 = 51;
const PROJECTION: u32 = 52;
const PACKED_VECTOR4: u32 = 53;

// An object's kind.
const OBJECT_EMPTY: u32 = 0;
const OBJECT_EXTERNAL: u32 = 1;
const OBJECT_INTERNAL: u32 = 2;
const OBJECT_EXTERNAL_INDEX: u32 = 3;

/// The node path encoding before format 3 counted the property as a sub-name.
const FORMAT_NODEPATH_PROPERTY_SPLIT: u32 = 3;

/// Decodes variants against a file's tables.
pub(super) struct Decoder<'t> {
    pub(super) tables: &'t mut Tables,
    depth: usize,
}

impl<'t> Decoder<'t> {
    pub(super) fn new(tables: &'t mut Tables) -> Self {
        Self { tables, depth: 0 }
    }

    /// The next variant.
    pub(super) fn variant(&mut self, r: &mut Reader<'_>) -> Result<V, BinaryError> {
        let tag = r.u32()?;
        if let Some(v) = scalar(tag, r)? {
            return Ok(v);
        }
        if let Some(v) = packed(tag, r)? {
            return Ok(v);
        }
        match tag {
            STRING => r.string().map(V::String),
            STRING_NAME => r.string().map(V::StringName),
            NODE_PATH => self.node_path(r).map(V::NodePath),
            OBJECT => self.object(r),
            DICTIONARY | ARRAY => self.nested(|d| d.container(tag, r)),
            other => Err(BinaryError::new(format!(
                "variant type {other} (before byte {}) is not one Godot 4 writes",
                r.position()
            ))),
        }
    }

    fn nested(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<V, BinaryError>,
    ) -> Result<V, BinaryError> {
        if self.depth >= MAX_DEPTH {
            return Err(BinaryError::new(format!(
                "values nest deeper than {MAX_DEPTH} levels"
            )));
        }
        self.depth += 1;
        let out = f(self);
        self.depth -= 1;
        out
    }

    fn container(&mut self, tag: u32, r: &mut Reader<'_>) -> Result<V, BinaryError> {
        // The top bit marks a shared container; the rest is the length.
        let len = (r.u32()? & 0x7FFF_FFFF) as usize;
        let per = if tag == ARRAY { 4 } else { 8 };
        if len.saturating_mul(per) > r.left() {
            return Err(BinaryError::new(format!(
                "a container of {len} items overruns the file"
            )));
        }
        if tag == ARRAY {
            let items = (0..len)
                .map(|_| self.variant(r))
                .collect::<Result<_, _>>()?;
            return Ok(V::Array(items));
        }
        let mut entries = Vec::with_capacity(len);
        for _ in 0..len {
            let key = self.variant(r)?;
            entries.push((key, self.variant(r)?));
        }
        Ok(V::Dictionary(entries))
    }

    /// `names/sub:names`, with a leading `/` when absolute.
    fn node_path(&mut self, r: &mut Reader<'_>) -> Result<String, BinaryError> {
        let names = usize::from(r.u16()?);
        let raw = r.u16()?;
        let absolute = raw & 0x8000 != 0;
        let mut subs = usize::from(raw & 0x7FFF);
        if self.tables.format < FORMAT_NODEPATH_PROPERTY_SPLIT {
            subs += 1;
        }
        let names = (0..names)
            .map(|_| self.tables.name(r))
            .collect::<Result<Vec<_>, _>>()?;
        let subs = (0..subs)
            .map(|_| self.tables.name(r))
            .collect::<Result<Vec<_>, _>>()?;
        let mut out = if absolute {
            "/".to_owned()
        } else {
            String::new()
        };
        out.push_str(&names.join("/"));
        for s in subs.iter().filter(|s| !s.is_empty()) {
            out.push(':');
            out.push_str(s);
        }
        Ok(out)
    }

    fn object(&mut self, r: &mut Reader<'_>) -> Result<V, BinaryError> {
        match r.u32()? {
            OBJECT_EMPTY => Ok(V::Nil),
            OBJECT_INTERNAL => {
                let index = r.u32()?;
                self.tables
                    .internal_ref(index)
                    .map(|id| V::Resource(ResourceRef::Internal(id)))
            }
            OBJECT_EXTERNAL_INDEX => {
                let index = r.u32()? as usize;
                self.tables
                    .external_ref(index)
                    .map(|id| V::Resource(ResourceRef::External(id)))
            }
            OBJECT_EXTERNAL => {
                let type_name = r.string()?;
                let path = r.string()?;
                let id = self.tables.add_external(type_name, path, None);
                Ok(V::Resource(ResourceRef::External(id)))
            }
            other => Err(BinaryError::new(format!("object kind {other} is unknown"))),
        }
    }
}

/// Fixed-size values; `None` when `tag` is not one.
fn scalar(tag: u32, r: &mut Reader<'_>) -> Result<Option<V>, BinaryError> {
    let v = match tag {
        NIL => V::Nil,
        BOOL => V::Bool(r.u32()? != 0),
        INT => V::Int(i64::from(r.i32()?)),
        INT64 => V::Int(r.i64()?),
        FLOAT => V::Float(r.real()?),
        DOUBLE => V::Float(r.f64()?),
        VECTOR2 => V::Vector2(r.reals()?),
        VECTOR2I => V::Vector2i(r.ints()?),
        RECT2 => V::Rect2(r.reals()?),
        RECT2I => V::Rect2i(r.ints()?),
        VECTOR3 => V::Vector3(r.reals()?),
        VECTOR3I => V::Vector3i(r.ints()?),
        VECTOR4 => V::Vector4(r.reals()?),
        VECTOR4I => V::Vector4i(r.ints()?),
        PLANE => V::Plane(r.reals()?),
        QUATERNION => V::Quaternion(r.reals()?),
        AABB => V::Aabb(r.reals()?),
        BASIS => V::Basis(r.reals()?),
        TRANSFORM2D => V::Transform2D(r.reals()?),
        TRANSFORM3D => V::Transform3D(r.reals()?),
        PROJECTION => V::Projection(r.reals()?),
        COLOR => V::Color(r.floats()?),
        RID => {
            r.u32()?;
            V::Rid
        }
        CALLABLE => V::Callable,
        SIGNAL => V::Signal,
        _ => return Ok(None),
    };
    Ok(Some(v))
}

/// Packed arrays; `None` when `tag` is not one.
fn packed(tag: u32, r: &mut Reader<'_>) -> Result<Option<V>, BinaryError> {
    let real = if r.real64 { 8 } else { 4 };
    let v = match tag {
        PACKED_BYTES => {
            let n = r.count(1)?;
            let bytes = r.take(n)?.to_vec();
            r.pad(n)?;
            V::PackedByteArray(bytes)
        }
        PACKED_INT32 => V::PackedInt32Array(repeat(r, 4, Reader::i32)?),
        PACKED_INT64 => V::PackedInt64Array(repeat(r, 8, Reader::i64)?),
        PACKED_FLOAT32 => V::PackedFloat32Array(repeat(r, 4, Reader::f32)?),
        PACKED_FLOAT64 => V::PackedFloat64Array(repeat(r, 8, Reader::f64)?),
        PACKED_STRING => V::PackedStringArray(repeat(r, 4, Reader::string)?),
        PACKED_VECTOR2 => V::PackedVector2Array(repeat(r, 2 * real, Reader::reals)?),
        PACKED_VECTOR3 => V::PackedVector3Array(repeat(r, 3 * real, Reader::reals)?),
        PACKED_VECTOR4 => V::PackedVector4Array(repeat(r, 4 * real, Reader::reals)?),
        PACKED_COLOR => V::PackedColorArray(repeat(r, 16, Reader::floats)?),
        _ => return Ok(None),
    };
    Ok(Some(v))
}

/// A count, then that many items read by `item` (each at least `size` bytes).
fn repeat<'a, T>(
    r: &mut Reader<'a>,
    size: usize,
    item: impl Fn(&mut Reader<'a>) -> Result<T, BinaryError>,
) -> Result<Vec<T>, BinaryError> {
    let n = r.count(size)?;
    (0..n).map(|_| item(r)).collect()
}
