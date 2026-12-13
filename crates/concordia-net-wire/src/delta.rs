//! Deltas of a property set against an acknowledged baseline (M22 22.1b).
//!
//! Layout: header (1 bit "has baseline", baseline tick varint if so, target tick varint), then
//! 1 bit choosing how the changed indices follow (0: a bit mask, 1: an ascending index list,
//! whichever is smaller), then each changed value through [`codec`](crate::codec), in index
//! order. A property absent from the current set keeps its baseline value: properties are
//! removed by despawning, never by a delta.

use std::collections::BTreeMap;

use bytes::Bytes;

use crate::codec::{MAX_VALUE_BYTES, decode_value, encode_value, round_trip};
use crate::{BitReader, BitWriter, Quantize, WireError};

/// The most property slots one delta can address.
const MAX_SLOTS: usize = u16::MAX as usize + 1;

/// A replicated property's index within its entity, stable for the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PropertyIndex(pub u16);

/// Property values as canonical wire bytes, by index.
pub type PropertyValues = BTreeMap<PropertyIndex, Bytes>;

/// A property set both peers hold, named by the tick it was taken on (none: the empty set).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Baseline {
    tick: Option<u64>,
    values: PropertyValues,
}

impl Baseline {
    /// The empty baseline every peer starts from.
    pub fn empty() -> Self {
        Self::default()
    }

    /// The property set taken on `tick`.
    pub fn at(tick: u64, values: PropertyValues) -> Self {
        Self {
            tick: Some(tick),
            values,
        }
    }

    /// The tick it was taken on; `None` for the empty baseline.
    pub fn tick(&self) -> Option<u64> {
        self.tick
    }

    /// Its values.
    pub fn values(&self) -> &PropertyValues {
        &self.values
    }

    /// Consumes it, returning its values.
    pub fn into_values(self) -> PropertyValues {
        self.values
    }
}

/// The header naming a delta's baseline and the tick it brings the receiver to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeltaHeader {
    /// The baseline's tick; `None` for the empty baseline (a full state).
    pub baseline: Option<u64>,
    /// The tick of the state the delta produces.
    pub tick: u64,
}

/// What [`write_delta`] wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    /// The baseline the receiver will hold after applying it (quantized values as received).
    pub next: Baseline,
    /// The properties it sent, ascending.
    pub changed: Vec<PropertyIndex>,
}

/// Writes the delta that brings `baseline` to `current` at `tick`; `rule` gives each quantization.
pub fn write_delta(
    w: &mut BitWriter,
    baseline: &Baseline,
    tick: u64,
    current: &PropertyValues,
    rule: impl Fn(PropertyIndex) -> Quantize,
) -> Result<Written, WireError> {
    let header = DeltaHeader {
        baseline: baseline.tick,
        tick,
    };
    check_order(header)?;
    let changes = changed_values(baseline, current, &rule)?;
    let changed: Vec<PropertyIndex> = changes.iter().map(|(i, _)| *i).collect();
    write_header(w, header);
    write_indices(w, &changed);
    for (index, bytes) in &changes {
        encode_value(w, bytes, rule(*index))?;
    }
    let mut next = baseline.values.clone();
    next.extend(changes);
    Ok(Written {
        next: Baseline::at(tick, next),
        changed,
    })
}

/// Reads a delta's header, so the receiver can find the baseline it names.
pub fn read_delta_header(r: &mut BitReader<'_>) -> Result<DeltaHeader, WireError> {
    let baseline = if r.read_bool()? {
        Some(r.read_varint()?)
    } else {
        None
    };
    let header = DeltaHeader {
        baseline,
        tick: r.read_varint()?,
    };
    check_order(header)?;
    Ok(header)
}

/// Applies the rest of a delta (after `header`) to `baseline`; refuses a different baseline.
pub fn apply_delta(
    r: &mut BitReader<'_>,
    header: DeltaHeader,
    baseline: &Baseline,
    rule: impl Fn(PropertyIndex) -> Quantize,
) -> Result<Baseline, WireError> {
    check_baseline(header, baseline)?;
    let indices = read_indices(r)?;
    let mut values = baseline.values.clone();
    for index in indices {
        values.insert(index, Bytes::from(decode_value(r, rule(index))?));
    }
    Ok(Baseline::at(header.tick, values))
}

/// Reads a whole delta and applies it to `baseline`.
pub fn read_delta(
    r: &mut BitReader<'_>,
    baseline: &Baseline,
    rule: impl Fn(PropertyIndex) -> Quantize,
) -> Result<Baseline, WireError> {
    let header = read_delta_header(r)?;
    apply_delta(r, header, baseline, rule)
}

fn check_order(header: DeltaHeader) -> Result<(), WireError> {
    match header.baseline {
        Some(base) if base >= header.tick => Err(WireError::Invalid(format!(
            "a delta to tick {} cannot start from the later or equal baseline tick {base}",
            header.tick
        ))),
        _ => Ok(()),
    }
}

fn check_baseline(header: DeltaHeader, baseline: &Baseline) -> Result<(), WireError> {
    if header.baseline == baseline.tick {
        return Ok(());
    }
    Err(WireError::BaselineMismatch(format!(
        "the delta was made against {}, but the baseline here is {}",
        describe(header.baseline),
        describe(baseline.tick)
    )))
}

fn describe(tick: Option<u64>) -> String {
    tick.map_or_else(|| "the empty baseline".into(), |t| format!("tick {t}"))
}

/// The properties whose received value would differ from the baseline, with that value.
fn changed_values(
    baseline: &Baseline,
    current: &PropertyValues,
    rule: &impl Fn(PropertyIndex) -> Quantize,
) -> Result<Vec<(PropertyIndex, Bytes)>, WireError> {
    let mut changes = Vec::new();
    for (index, bytes) in current {
        let received = received_bytes(bytes, rule(*index))?;
        if baseline.values.get(index) != Some(&received) {
            changes.push((*index, received));
        }
    }
    Ok(changes)
}

fn received_bytes(bytes: &Bytes, rule: Quantize) -> Result<Bytes, WireError> {
    if rule.is_exact() {
        if bytes.len() > MAX_VALUE_BYTES {
            return Err(WireError::Invalid(format!(
                "a {}-byte value is over the {MAX_VALUE_BYTES}-byte limit",
                bytes.len()
            )));
        }
        return Ok(bytes.clone());
    }
    round_trip(bytes, rule).map(Bytes::from)
}

fn write_header(w: &mut BitWriter, header: DeltaHeader) {
    w.write_bool(header.baseline.is_some());
    if let Some(base) = header.baseline {
        w.write_varint(base);
    }
    w.write_varint(header.tick);
}

fn varint_bits(value: u64) -> usize {
    let groups = (64 - value.leading_zeros() as usize).div_ceil(7).max(1);
    groups * 8
}

/// The gaps an ascending index list is sent as: the first index, then each step minus one.
fn gaps(indices: &[PropertyIndex]) -> impl Iterator<Item = u64> + '_ {
    indices.iter().enumerate().map(move |(i, idx)| match i {
        0 => u64::from(idx.0),
        _ => u64::from(idx.0 - indices[i - 1].0 - 1),
    })
}

fn mask_bits(indices: &[PropertyIndex]) -> usize {
    let len = indices.last().map_or(0, |i| usize::from(i.0) + 1);
    varint_bits(len as u64) + len
}

fn list_bits(indices: &[PropertyIndex]) -> usize {
    varint_bits(indices.len() as u64) + gaps(indices).map(varint_bits).sum::<usize>()
}

fn write_indices(w: &mut BitWriter, indices: &[PropertyIndex]) {
    debug_assert!(indices.windows(2).all(|p| p[0] < p[1]));
    let use_list = list_bits(indices) < mask_bits(indices);
    w.write_bool(use_list);
    if use_list {
        w.write_varint(indices.len() as u64);
        gaps(indices).for_each(|g| w.write_varint(g));
        return;
    }
    let len = indices.last().map_or(0, |i| usize::from(i.0) + 1);
    w.write_varint(len as u64);
    let mut next = indices.iter().peekable();
    for slot in 0..len {
        let set = next.peek().is_some_and(|i| usize::from(i.0) == slot);
        if set {
            next.next();
        }
        w.write_bool(set);
    }
}

fn read_count(r: &mut BitReader<'_>, what: &str) -> Result<usize, WireError> {
    let n = r.read_varint()?;
    usize::try_from(n)
        .ok()
        .filter(|&n| n <= MAX_SLOTS)
        .ok_or_else(|| WireError::Invalid(format!("{what} {n} is over the {MAX_SLOTS} limit")))
}

fn read_indices(r: &mut BitReader<'_>) -> Result<Vec<PropertyIndex>, WireError> {
    if r.read_bool()? {
        read_index_list(r)
    } else {
        read_mask(r)
    }
}

fn read_mask(r: &mut BitReader<'_>) -> Result<Vec<PropertyIndex>, WireError> {
    let len = read_count(r, "mask length")?;
    let mut out = Vec::new();
    for slot in 0..len {
        if r.read_bool()? {
            out.push(to_index(slot as u64)?);
        }
    }
    Ok(out)
}

fn read_index_list(r: &mut BitReader<'_>) -> Result<Vec<PropertyIndex>, WireError> {
    let count = read_count(r, "index count")?;
    let mut out: Vec<PropertyIndex> = Vec::new();
    for _ in 0..count {
        let gap = r.read_varint()?;
        let index = match out.last() {
            None => gap,
            Some(prev) => u64::from(prev.0)
                .checked_add(gap)
                .and_then(|v| v.checked_add(1))
                .ok_or_else(|| WireError::Invalid("property index overflows".into()))?,
        };
        out.push(to_index(index)?);
    }
    Ok(out)
}

fn to_index(value: u64) -> Result<PropertyIndex, WireError> {
    u16::try_from(value)
        .map(PropertyIndex)
        .map_err(|_| WireError::Invalid(format!("property index {value} is over {}", u16::MAX)))
}
