//! Encoding replicated values: reflect wire bytes plus quantization (M22 22.1b).
//!
//! A value is always `concordia_reflect::wire` canonical bytes. `Exact` sends them as a varint
//! length and the bytes. A numeric rule reads them as little-endian `f32`s: `Range`/`Unit` take
//! 1 to 4 floats (`f32`, `Vec2`, `Vec3`, `Vec4`, `[f32; N]`), sending the count in 2 bits;
//! `Rotation` takes exactly one quaternion (16 bytes, `[x, y, z, w]`).
//!
//! The hot path carries no type: the rule plus the byte length decide. That a rule fits the
//! property's reflected type is checked once, when the property is registered, with
//! [`ValueShape::of`] and [`check_rule`].

use concordia_reflect::{Primitive, Shape, TypeInfo};

use crate::{BitReader, BitWriter, Quantize, WireError};

/// The largest value, in canonical wire bytes, the codec sends.
pub const MAX_VALUE_BYTES: usize = 1 << 20;

/// The most floats a `Range`/`Unit` value holds.
const MAX_FLOATS: usize = 4;

/// Bytes in one quaternion.
const QUAT_BYTES: usize = 16;

/// What a reflected type looks like to the numeric quantize rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueShape {
    /// Anything the numeric rules cannot take; only `Exact` applies.
    Opaque,
    /// `n` consecutive `f32`s (1..=4): `f32`, glam `Vec2`/`Vec3`/`Vec4`, `[f32; n]`.
    Floats(u8),
    /// A glam `Quat` (`[x, y, z, w]`).
    Quat,
}

impl ValueShape {
    /// The shape of `info`, looking through newtype wrappers.
    pub fn of(info: &'static TypeInfo) -> Self {
        let info = peel(info);
        if info.name == "Quat" || info.widget == Some("quat") {
            return Self::Quat;
        }
        match &info.shape {
            Shape::Primitive(Primitive::F32) => Self::Floats(1),
            Shape::Array { elem, len } if (1..=MAX_FLOATS).contains(len) && is_f32(elem.info()) => {
                Self::Floats(*len as u8)
            }
            _ => Self::Opaque,
        }
    }
}

fn peel(mut info: &'static TypeInfo) -> &'static TypeInfo {
    while let Shape::Newtype { inner, .. } = &info.shape {
        info = inner.info();
    }
    info
}

fn is_f32(info: &'static TypeInfo) -> bool {
    matches!(peel(info).shape, Shape::Primitive(Primitive::F32))
}

/// Checks that `rule` is valid and fits a value of `shape`.
pub fn check_rule(shape: ValueShape, rule: Quantize) -> Result<(), WireError> {
    rule.validate()?;
    let fits = match rule {
        Quantize::Exact => true,
        Quantize::Range { .. } | Quantize::Unit { .. } => {
            matches!(shape, ValueShape::Floats(n) if (1..=MAX_FLOATS as u8).contains(&n))
        }
        Quantize::Rotation { .. } => shape == ValueShape::Quat,
    };
    if fits {
        Ok(())
    } else {
        Err(WireError::Invalid(format!(
            "quantize rule {rule:?} does not fit a value of shape {shape:?}"
        )))
    }
}

/// Writes one value's canonical wire `bytes` under `rule`.
pub fn encode_value(w: &mut BitWriter, bytes: &[u8], rule: Quantize) -> Result<(), WireError> {
    rule.validate()?;
    match rule {
        Quantize::Exact => encode_exact(w, bytes),
        Quantize::Range { .. } | Quantize::Unit { .. } => encode_floats(w, bytes, rule),
        Quantize::Rotation { .. } => rule.encode_rotation(w, quat_from_bytes(bytes)?),
    }
}

/// Reads one value written by [`encode_value`] with the same rule, as canonical wire bytes.
pub fn decode_value(r: &mut BitReader<'_>, rule: Quantize) -> Result<Vec<u8>, WireError> {
    rule.validate()?;
    match rule {
        Quantize::Exact => decode_exact(r),
        Quantize::Range { .. } | Quantize::Unit { .. } => decode_floats(r, rule),
        Quantize::Rotation { .. } => Ok(quat_to_bytes(rule.decode_rotation(r)?)),
    }
}

/// Reads one value and checks it is a valid canonical value of `info`.
pub fn decode_checked(
    r: &mut BitReader<'_>,
    rule: Quantize,
    info: &'static TypeInfo,
) -> Result<Vec<u8>, WireError> {
    let bytes = decode_value(r, rule)?;
    concordia_reflect::wire::validate(&bytes, info)?;
    Ok(bytes)
}

/// The bytes a receiver gets for `bytes` under `rule` (what the sender keeps as its baseline).
pub fn round_trip(bytes: &[u8], rule: Quantize) -> Result<Vec<u8>, WireError> {
    if rule.is_exact() {
        check_len(bytes.len())?;
        return Ok(bytes.to_vec());
    }
    let mut w = BitWriter::new();
    encode_value(&mut w, bytes, rule)?;
    let packed = w.finish();
    decode_value(&mut BitReader::new(&packed), rule)
}

fn check_len(len: usize) -> Result<(), WireError> {
    if len > MAX_VALUE_BYTES {
        return Err(WireError::Invalid(format!(
            "a {len}-byte value is over the {MAX_VALUE_BYTES}-byte limit"
        )));
    }
    Ok(())
}

fn encode_exact(w: &mut BitWriter, bytes: &[u8]) -> Result<(), WireError> {
    check_len(bytes.len())?;
    w.write_varint(bytes.len() as u64);
    w.write_bytes(bytes);
    Ok(())
}

fn decode_exact(r: &mut BitReader<'_>) -> Result<Vec<u8>, WireError> {
    let len = usize::try_from(r.read_varint()?)
        .map_err(|_| WireError::Invalid("value length does not fit in memory".into()))?;
    check_len(len)?;
    r.read_bytes(len)
}

fn floats_from_bytes(bytes: &[u8]) -> Result<Vec<f32>, WireError> {
    let n = bytes.len() / 4;
    if !bytes.len().is_multiple_of(4) || !(1..=MAX_FLOATS).contains(&n) {
        return Err(WireError::Invalid(format!(
            "a range or unit rule needs 1 to {MAX_FLOATS} f32s, got {} bytes",
            bytes.len()
        )));
    }
    let (chunks, _) = bytes.as_chunks::<4>();
    Ok(chunks.iter().map(|c| f32::from_le_bytes(*c)).collect())
}

fn encode_floats(w: &mut BitWriter, bytes: &[u8], rule: Quantize) -> Result<(), WireError> {
    let floats = floats_from_bytes(bytes)?;
    w.write_bits(floats.len() as u64 - 1, 2)?;
    floats.iter().try_for_each(|&f| rule.encode_f32(w, f))
}

fn decode_floats(r: &mut BitReader<'_>, rule: Quantize) -> Result<Vec<u8>, WireError> {
    let n = r.read_bits(2)? as usize + 1;
    let mut out = Vec::with_capacity(n * 4);
    for _ in 0..n {
        out.extend_from_slice(&rule.decode_f32(r)?.to_le_bytes());
    }
    Ok(out)
}

fn quat_from_bytes(bytes: &[u8]) -> Result<[f32; 4], WireError> {
    if bytes.len() != QUAT_BYTES {
        return Err(WireError::Invalid(format!(
            "a rotation rule needs a {QUAT_BYTES}-byte quaternion, got {} bytes",
            bytes.len()
        )));
    }
    let mut q = [0.0f32; 4];
    for (c, b) in q.iter_mut().zip(bytes.as_chunks::<4>().0) {
        *c = f32::from_le_bytes(*b);
    }
    Ok(q)
}

fn quat_to_bytes(q: [f32; 4]) -> Vec<u8> {
    q.iter().flat_map(|c| c.to_le_bytes()).collect()
}
