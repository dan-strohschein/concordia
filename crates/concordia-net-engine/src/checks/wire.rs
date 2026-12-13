//! The CHECKS channel's two messages. Each starts with a kind byte and a version byte; numbers
//! are varints, digests 8 little-endian bytes, names length-prefixed UTF-8. Trailing bytes,
//! unordered entries and unknown kinds are refused.

use bytes::Bytes;
use concordia_net_wire::{BitReader, BitWriter};
use concordia_replication::{NetId, PropertyId};

use crate::NetEngineError;

/// The format version of both messages.
pub const CHECKS_VERSION: u8 = 1;
const CHECKPOINT_TAG: u8 = 1;
const REPORT_TAG: u8 = 2;
/// The smallest encoded entry: three one-byte varints and the 8-byte digest.
const MIN_ENTRY_BYTES: usize = 11;
/// The longest component name a report carries.
pub const MAX_COMPONENT_NAME: usize = 256;

/// One acknowledged property in a checkpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckEntry {
    /// The entity.
    pub entity: NetId,
    /// The property.
    pub property: PropertyId,
    /// The packet whose value the client acknowledged.
    pub sequence: u64,
    /// FNV-1a 64 of the acknowledged (quantized) value bytes.
    pub digest: u64,
}

/// What a connection acknowledged, as the server saw it on `tick`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkpoint {
    /// The server tick it was taken on.
    pub tick: u64,
    /// Every acknowledged property, in (entity, property) order.
    pub entries: Vec<CheckEntry>,
}

/// How a client's state differed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MismatchKind {
    /// The replica holds the acknowledged packet's value, but different bytes.
    Value = 1,
    /// The replica lacks an acknowledged value (or holds an older one).
    Stale = 2,
    /// The replica lacks an acknowledged entity that wasn't despawned since.
    MissingEntity = 3,
    /// The world's component value differs from the replica's.
    World = 4,
    /// The world lacks a replicated entity or component the replica has.
    MissingInWorld = 5,
}

/// The first difference a client found against a checkpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MismatchReport {
    /// The checkpoint's server tick.
    pub tick: u64,
    /// What differed.
    pub kind: MismatchKind,
    /// The first differing entity.
    pub entity: NetId,
    /// Its first differing property.
    pub property: PropertyId,
    /// That property's component.
    pub component: String,
    /// How many properties differed in all.
    pub differing: u32,
}

/// Encodes a checkpoint; errors unless entries are strictly ordered.
pub fn encode_checkpoint(checkpoint: &Checkpoint) -> Result<Bytes, NetEngineError> {
    check_order(&checkpoint.entries)?;
    let mut w = header(CHECKPOINT_TAG);
    w.write_varint(checkpoint.tick);
    w.write_varint(checkpoint.entries.len() as u64);
    for e in &checkpoint.entries {
        w.write_varint(u64::from(e.entity.0));
        w.write_varint(u64::from(e.property.0));
        w.write_varint(e.sequence);
        w.write_bytes(&e.digest.to_le_bytes());
    }
    Ok(Bytes::from(w.finish()))
}

/// Decodes a checkpoint, validating everything.
pub fn decode_checkpoint(bytes: &[u8]) -> Result<Checkpoint, NetEngineError> {
    let mut r = BitReader::new(bytes);
    read_header(&mut r, CHECKPOINT_TAG, "checkpoint")?;
    let tick = r.read_varint()?;
    let count = read_count(&mut r)?;
    let entries = (0..count)
        .map(|_| read_entry(&mut r))
        .collect::<Result<Vec<_>, _>>()?;
    finish(&r, "checkpoint")?;
    check_order(&entries)?;
    Ok(Checkpoint { tick, entries })
}

/// Encodes a mismatch report; errors on an over-long component name.
pub fn encode_report(report: &MismatchReport) -> Result<Bytes, NetEngineError> {
    check_name(&report.component)?;
    let mut w = header(REPORT_TAG);
    w.write_varint(report.tick);
    w.write_bytes(&[report.kind as u8]);
    w.write_varint(u64::from(report.entity.0));
    w.write_varint(u64::from(report.property.0));
    w.write_varint(u64::from(report.differing));
    w.write_varint(report.component.len() as u64);
    w.write_bytes(report.component.as_bytes());
    Ok(Bytes::from(w.finish()))
}

/// Decodes a mismatch report, validating everything.
pub fn decode_report(bytes: &[u8]) -> Result<MismatchReport, NetEngineError> {
    let mut r = BitReader::new(bytes);
    read_header(&mut r, REPORT_TAG, "mismatch report")?;
    let tick = r.read_varint()?;
    let kind = kind_of(byte(&mut r)?)?;
    let entity = NetId(narrow(r.read_varint()?, "entity id")?);
    let property = PropertyId(narrow(r.read_varint()?, "property id")?);
    let differing = narrow(r.read_varint()?, "differing count")?;
    let component = read_name(&mut r)?;
    finish(&r, "mismatch report")?;
    Ok(MismatchReport {
        tick,
        kind,
        entity,
        property,
        component,
        differing,
    })
}

fn header(tag: u8) -> BitWriter {
    let mut w = BitWriter::new();
    w.write_bytes(&[tag, CHECKS_VERSION]);
    w
}

fn read_header(r: &mut BitReader<'_>, tag: u8, what: &str) -> Result<(), NetEngineError> {
    let found = byte(r)?;
    if found != tag {
        return Err(invalid(format!(
            "expected a {what} (kind {tag}), got kind {found}"
        )));
    }
    let version = byte(r)?;
    if version != CHECKS_VERSION {
        return Err(invalid(format!(
            "{what} version {version}; this build reads version {CHECKS_VERSION}"
        )));
    }
    Ok(())
}

fn read_count(r: &mut BitReader<'_>) -> Result<usize, NetEngineError> {
    let count = r.read_varint()?;
    let most = r.remaining_bits() / 8 / MIN_ENTRY_BYTES;
    match usize::try_from(count) {
        Ok(n) if n <= most => Ok(n),
        _ => Err(invalid(format!(
            "a checkpoint claims {count} entries but has room for at most {most}"
        ))),
    }
}

fn read_entry(r: &mut BitReader<'_>) -> Result<CheckEntry, NetEngineError> {
    let entity = NetId(narrow(r.read_varint()?, "entity id")?);
    let property = PropertyId(narrow(r.read_varint()?, "property id")?);
    let sequence = r.read_varint()?;
    let raw: [u8; 8] = r
        .read_bytes(8)?
        .try_into()
        .map_err(|_| invalid("a digest is not 8 bytes".into()))?;
    Ok(CheckEntry {
        entity,
        property,
        sequence,
        digest: u64::from_le_bytes(raw),
    })
}

fn read_name(r: &mut BitReader<'_>) -> Result<String, NetEngineError> {
    let len = r.read_varint()?;
    let len = usize::try_from(len)
        .ok()
        .filter(|&n| n <= MAX_COMPONENT_NAME)
        .ok_or_else(|| invalid(format!("a component name of {len} bytes is too long")))?;
    String::from_utf8(r.read_bytes(len)?)
        .map_err(|_| invalid("a component name is not UTF-8".into()))
}

fn check_name(name: &str) -> Result<(), NetEngineError> {
    match name.len() <= MAX_COMPONENT_NAME {
        true => Ok(()),
        false => Err(invalid(format!(
            "component name {name:?} is longer than {MAX_COMPONENT_NAME} bytes"
        ))),
    }
}

fn check_order(entries: &[CheckEntry]) -> Result<(), NetEngineError> {
    let ordered = entries
        .windows(2)
        .all(|w| (w[0].entity, w[0].property) < (w[1].entity, w[1].property));
    match ordered {
        true => Ok(()),
        false => Err(invalid(
            "checkpoint entries are not in strictly ascending (entity, property) order".into(),
        )),
    }
}

fn kind_of(raw: u8) -> Result<MismatchKind, NetEngineError> {
    Ok(match raw {
        1 => MismatchKind::Value,
        2 => MismatchKind::Stale,
        3 => MismatchKind::MissingEntity,
        4 => MismatchKind::World,
        5 => MismatchKind::MissingInWorld,
        other => return Err(invalid(format!("unknown mismatch kind {other}"))),
    })
}

fn byte(r: &mut BitReader<'_>) -> Result<u8, NetEngineError> {
    Ok(r.read_bits(8)? as u8)
}

fn narrow<T: TryFrom<u64>>(value: u64, what: &str) -> Result<T, NetEngineError> {
    T::try_from(value).map_err(|_| invalid(format!("{what} {value} is out of range")))
}

fn finish(r: &BitReader<'_>, what: &str) -> Result<(), NetEngineError> {
    match r.remaining_bits() {
        0 => Ok(()),
        bits => Err(invalid(format!(
            "{} trailing bytes after a {what}",
            bits / 8
        ))),
    }
}

fn invalid(message: String) -> NetEngineError {
    NetEngineError::World(format!("checks: {message}"))
}
