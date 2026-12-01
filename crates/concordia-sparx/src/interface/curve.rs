//! `curve`: 1D curves and gradients from text (`Curve("0.0: 1.0, 1.0: 0.0")`) or assets
//! (`Curve("asset:<id>")`), baked to 256-entry `float4` LUTs ([`bake_curve`], cached in the DDC by
//! [`curve_lut_cached`]) and sampled with linear filtering. `Curve` module arguments use it: the
//! codegen samples the argument's curve over the particle's normalized age.
//!
//! **Curve text:** comma-separated `time: value` keys, times finite in [0, 1] and increasing,
//! values a number or a tuple of 2–4 numbers, every key the same width. Between keys the curve is
//! linear; before the first and after the last it holds.
//!
//! ```
//! use concordia_sparx::interface::{bake_curve, parse_curve};
//! let c = parse_curve("0.0: 0.0, 1.0: (2.0)").unwrap_or_else(|e| panic!("{e}"));
//! assert_eq!(c.eval(0.5)[0], 1.0);
//! assert_eq!(bake_curve(&c).sample(0.5)[0], 1.0);
//! ```

use std::sync::Arc;

use concordia_core::ddc::{Ddc, DdcKey};

use super::{
    DataInterface, EmitterResources, FrameInputs, InterfaceBinding, InterfaceError,
    InterfaceMirror, InterfaceParam, ResourceRef, mirror_any,
};
use crate::validate::ASSET_PREFIX;

const API: &str = include_str!("slang/curve.slang");

/// Entries in a baked curve.
pub const CURVE_LUT_SIZE: usize = 256;

/// A problem with a curve.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CurveError {
    /// The text doesn't parse.
    #[error("curve text: {0}")]
    Syntax(String),
    /// An asset curve isn't known.
    #[error("no curve asset is `{0}`")]
    UnknownAsset(String),
}

/// A piecewise-linear curve of 1–4 components.
#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    /// Keys `(time, value)`, by increasing time; unused components are 0.
    pub keys: Vec<(f32, [f32; 4])>,
    /// Components per value (1–4).
    pub width: u8,
}

impl Curve {
    /// The value at `t` (held before the first key and after the last).
    pub fn eval(&self, t: f32) -> [f32; 4] {
        let keys = &self.keys;
        let (first, last) = (keys[0], keys[keys.len() - 1]);
        if t <= first.0 {
            return first.1;
        }
        if t >= last.0 {
            return last.1;
        }
        let i = keys.partition_point(|k| k.0 <= t);
        let (a, b) = (keys[i - 1], keys[i]);
        let f = (t - a.0) / (b.0 - a.0);
        [0, 1, 2, 3].map(|c| a.1[c] + (b.1[c] - a.1[c]) * f)
    }

    /// The content key of its LUT.
    pub fn key(&self) -> CurveKey {
        let mut h = blake3::Hasher::new();
        h.update(b"concordia-sparx-curve-lut-v1");
        h.update(&[self.width]);
        for (t, v) in &self.keys {
            h.update(&t.to_le_bytes());
            for c in v {
                h.update(&c.to_le_bytes());
            }
        }
        CurveKey(h.finalize().to_hex().to_string())
    }
}

/// A baked curve's content key (BLAKE3 hex).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CurveKey(pub String);

/// Parses curve text (see the module doc).
pub fn parse_curve(text: &str) -> Result<Curve, CurveError> {
    let err = |m: String| CurveError::Syntax(m);
    let mut keys = Vec::new();
    let mut width = None;
    for (i, part) in split_top(text).into_iter().enumerate() {
        let (t, v) = part
            .split_once(':')
            .ok_or_else(|| err(format!("key {i} `{part}` is not `time: value`")))?;
        let t: f32 = t
            .trim()
            .parse()
            .map_err(|_| err(format!("key {i}'s time `{}` is not a number", t.trim())))?;
        if !(0.0..=1.0).contains(&t) {
            return Err(err(format!("key {i}'s time {t} is outside [0, 1]")));
        }
        if let Some((last, _)) = keys.last()
            && t <= *last
        {
            return Err(err(format!("key {i}'s time {t} doesn't increase")));
        }
        let values = parse_value(v.trim()).map_err(|m| err(format!("key {i}: {m}")))?;
        match width {
            None => width = Some(values.len()),
            Some(w) if w != values.len() => {
                return Err(err(format!(
                    "key {i} has {} components, the first key {w}",
                    values.len()
                )));
            }
            Some(_) => {}
        }
        let mut value = [0.0; 4];
        value[..values.len()].copy_from_slice(&values);
        keys.push((t, value));
    }
    let width = width.ok_or_else(|| err("a curve needs at least one key".to_owned()))?;
    Ok(Curve {
        keys,
        width: width as u8,
    })
}

/// Splits on commas outside parentheses.
fn split_top(text: &str) -> Vec<&str> {
    let (mut depth, mut start, mut out) = (0i32, 0, Vec::new());
    for (i, ch) in text.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push(text[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    let last = text[start..].trim();
    if !last.is_empty() || !out.is_empty() {
        out.push(last);
    }
    out
}

fn parse_value(v: &str) -> Result<Vec<f32>, String> {
    let inner = match (v.strip_prefix('('), v.strip_suffix(')')) {
        (Some(_), Some(_)) => &v[1..v.len() - 1],
        _ => v,
    };
    let parts: Vec<f32> = inner
        .split(',')
        .map(|p| {
            p.trim()
                .parse::<f32>()
                .ok()
                .filter(|x| x.is_finite())
                .ok_or_else(|| format!("`{}` is not a finite number", p.trim()))
        })
        .collect::<Result<_, _>>()?;
    match parts.len() {
        1..=4 => Ok(parts),
        n => Err(format!("a value has 1 to 4 components, found {n}")),
    }
}

/// Resolves `asset:` curves (validation and binding look them up through it).
pub trait CurveResolver {
    /// The curve asset `reference` names, `Ok(None)` when unknown.
    fn resolve_curve(&self, reference: &str) -> Result<Option<Curve>, String>;
}

/// Resolves no curve assets.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoCurveAssets;

impl CurveResolver for NoCurveAssets {
    fn resolve_curve(&self, _reference: &str) -> Result<Option<Curve>, String> {
        Ok(None)
    }
}

/// A curve baked to [`CURVE_LUT_SIZE`] `float4` entries at `t = i / 255`.
#[derive(Debug, Clone, PartialEq)]
pub struct CurveLut {
    /// The content key.
    pub key: CurveKey,
    /// The entries.
    pub entries: Vec<[f32; 4]>,
}

impl CurveLut {
    /// The LUT as the GPU reads it (16 bytes an entry, little-endian).
    pub fn bytes(&self) -> Vec<u8> {
        self.entries
            .iter()
            .flatten()
            .flat_map(|c| c.to_le_bytes())
            .collect()
    }

    fn from_bytes(key: CurveKey, bytes: &[u8]) -> Option<Self> {
        (bytes.len() == CURVE_LUT_SIZE * 16).then(|| Self {
            key,
            entries: bytes
                .as_chunks::<16>()
                .0
                .iter()
                .map(|e| {
                    [0, 1, 2, 3].map(|c| {
                        f32::from_le_bytes([e[c * 4], e[c * 4 + 1], e[c * 4 + 2], e[c * 4 + 3]])
                    })
                })
                .collect(),
        })
    }

    /// `sparx_curve`: linear filtering between the two entries around `t` (clamped to [0, 1]).
    pub fn sample(&self, t: f32) -> [f32; 4] {
        let last = (CURVE_LUT_SIZE - 1) as f32;
        let x = t.clamp(0.0, 1.0) * last;
        let i = (x as usize).min(CURVE_LUT_SIZE - 2);
        let f = x - i as f32;
        let (a, b) = (self.entries[i], self.entries[i + 1]);
        [0, 1, 2, 3].map(|c| a[c] + (b[c] - a[c]) * f)
    }
}

/// Bakes `curve` (deterministic: the same curve, the same bytes).
pub fn bake_curve(curve: &Curve) -> CurveLut {
    let last = (CURVE_LUT_SIZE - 1) as f32;
    CurveLut {
        key: curve.key(),
        entries: (0..CURVE_LUT_SIZE)
            .map(|i| curve.eval(i as f32 / last))
            .collect(),
    }
}

/// `curve`'s LUT from the DDC, baked and stored on a miss.
pub fn curve_lut_cached(ddc: &Ddc, curve: &Curve) -> Result<CurveLut, String> {
    let key = curve.key();
    let ddc_key = DdcKey::of(&[b"sparx-curve-lut", key.0.as_bytes()]);
    if let Some(bytes) = ddc.get(&ddc_key).map_err(|e| e.to_string())?
        && let Some(lut) = CurveLut::from_bytes(key.clone(), &bytes)
    {
        return Ok(lut);
    }
    let lut = bake_curve(curve);
    ddc.put(&ddc_key, &lut.bytes()).map_err(|e| e.to_string())?;
    Ok(lut)
}

/// The curve a `Curve(..)` argument names: its text, or an asset through `frame`'s curves.
fn resolve(text: &str, inputs: &FrameInputs) -> Result<Curve, InterfaceError> {
    let invalid = |reason: String| InterfaceError::Invalid {
        interface: CurveInterface::NAME.to_owned(),
        reason,
    };
    if text.starts_with(ASSET_PREFIX) {
        return inputs
            .frame
            .curves
            .get(text)
            .cloned()
            .ok_or_else(|| invalid(CurveError::UnknownAsset(text.to_owned()).to_string()));
    }
    parse_curve(text).map_err(|e| invalid(e.to_string()))
}

/// The `curve` interface.
#[derive(Debug, Clone, Copy, Default)]
pub struct CurveInterface;

impl CurveInterface {
    /// Its name.
    pub const NAME: &'static str = "curve";

    /// The baked LUTs of the emitter's curves, in slot order.
    pub fn luts(&self, inputs: &FrameInputs) -> Result<Vec<CurveLut>, InterfaceError> {
        let emitter = inputs.emitter(Self::NAME)?;
        EmitterResources::of(emitter)
            .curves
            .iter()
            .map(|c| resolve(c, inputs).map(|c| bake_curve(&c)))
            .collect()
    }
}

impl DataInterface for CurveInterface {
    fn name(&self) -> &str {
        Self::NAME
    }

    fn version(&self) -> u32 {
        1
    }

    fn slang_api(&self) -> String {
        API.to_owned()
    }

    fn params(&self) -> Vec<InterfaceParam> {
        vec![
            InterfaceParam {
                name: "sparx_curve".to_owned(),
                signature: "float4 sparx_curve(SparxCtx ctx, uint curve, float t)".to_owned(),
                doc: "The emitter's `curve`-th curve at `t` in [0, 1], linearly filtered."
                    .to_owned(),
            },
            InterfaceParam {
                name: "sparx_curve_at_age".to_owned(),
                signature:
                    "float4 sparx_curve_at_age(SparxCtx ctx, uint curve, float age, float lifetime)"
                        .to_owned(),
                doc: "The curve over a particle's normalized age (what `Curve(..)` arguments use)."
                    .to_owned(),
            },
        ]
    }

    fn bind(&self, inputs: &FrameInputs) -> Result<InterfaceBinding, InterfaceError> {
        let luts = self.luts(inputs)?;
        let mut b = InterfaceBinding::default();
        b.word(luts.len() as u32);
        for lut in luts {
            b.resource(ResourceRef::Data {
                key: lut.key.0.clone(),
                bytes: Arc::new(lut.bytes()),
            });
        }
        Ok(b)
    }

    fn cpu_mirror(&self, inputs: &FrameInputs) -> Result<Box<dyn InterfaceMirror>, InterfaceError> {
        Ok(Box::new(CurveMirror {
            luts: self.luts(inputs)?,
        }))
    }
}

/// The CPU mirror of `curve`.
#[derive(Debug, Clone, PartialEq)]
pub struct CurveMirror {
    /// The emitter's LUTs, in slot order.
    pub luts: Vec<CurveLut>,
}

mirror_any!(CurveMirror);

impl CurveMirror {
    /// `sparx_curve` (zero for a slot out of range).
    pub fn sample(&self, curve: u32, t: f32) -> [f32; 4] {
        self.luts
            .get(curve as usize)
            .map_or([0.0; 4], |l| l.sample(t))
    }

    /// `sparx_curve_at_age`.
    pub fn at_age(&self, curve: u32, age: f32, lifetime: f32) -> [f32; 4] {
        let t = match lifetime > 0.0 {
            true => (age / lifetime).clamp(0.0, 1.0),
            false => 0.0,
        };
        self.sample(curve, t)
    }
}
