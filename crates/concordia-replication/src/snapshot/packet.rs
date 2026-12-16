//! The replication packet: encoding records, fitting them to a budget, and decoding.
//!
//! Layout (every field byte-aligned; varints are `BitWriter::write_varint`):
//! `version: u8, sequence: varint, tick: varint, record*, 0u8` where each record is
//! `1, net_id, archetype_len, archetype, prop_count, prop*` (spawn),
//! `2, net_id, prop_count, prop*` (update), `3, net_id` (despawn) or
//! `4, net_id, cleared_count, property_id*, prop_count, prop*` (an update that also clears
//! properties the client must drop), and each prop is `property_id, value_len, value`: the
//! quantized canonical bytes. A property with a non-`Exact` rule in the shared
//! [`crate::RuleTable`] is instead `property_id, packed` (bit-packed, padded to a byte).

use bytes::Bytes;
use concordia_net_wire::{BitReader, BitWriter, WireError};

use crate::{NetId, PropertyId, RuleTable};

/// The packet format version, the first byte of every packet.
pub const FORMAT_VERSION: u8 = 2;

const KIND_END: u8 = 0;
const KIND_SPAWN: u8 = 1;
const KIND_UPDATE: u8 = 2;
const KIND_DESPAWN: u8 = 3;
const KIND_UPDATE_CLEARING: u8 = 4;

/// The longest archetype name a spawn may carry.
pub const MAX_ARCHETYPE_BYTES: usize = 255;

/// One property value on the wire.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PropValue {
    pub(crate) id: PropertyId,
    /// The quantized canonical bytes (the baseline the server compares and stores).
    pub(crate) value: Bytes,
    /// The bytes that travel (`value` packed by the rule table, or `value` itself).
    pub(crate) wire: Bytes,
    /// True if `wire` is bit-packed (self-delimiting, so it has no length prefix).
    pub(crate) packed: bool,
}

impl PropValue {
    /// A value that travels as itself.
    pub(crate) fn plain(id: PropertyId, value: Bytes) -> Self {
        Self {
            id,
            wire: value.clone(),
            value,
            packed: false,
        }
    }
}

/// One entity record.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Record {
    Spawn {
        id: NetId,
        archetype: String,
        props: Vec<PropValue>,
    },
    Update {
        id: NetId,
        props: Vec<PropValue>,
        /// Properties the client must drop (hidden, removed or no longer sent).
        cleared: Vec<PropertyId>,
    },
    Despawn {
        id: NetId,
    },
}

impl Record {
    /// The entity the record is about.
    pub(crate) fn id(&self) -> NetId {
        match self {
            Record::Spawn { id, .. } | Record::Update { id, .. } | Record::Despawn { id } => *id,
        }
    }
}

/// A decoded packet.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Packet {
    pub(crate) sequence: u64,
    pub(crate) tick: u64,
    pub(crate) records: Vec<Record>,
}

/// Bytes a varint of `value` takes.
pub(crate) fn varint_len(mut value: u64) -> usize {
    let mut n = 1;
    while value >= 0x80 {
        value >>= 7;
        n += 1;
    }
    n
}

/// The packet header bytes.
pub(crate) fn encode_header(sequence: u64, tick: u64) -> Vec<u8> {
    let mut w = BitWriter::new();
    w.write_bytes(&[FORMAT_VERSION]);
    w.write_varint(sequence);
    w.write_varint(tick);
    w.finish()
}

/// Joins a header and encoded records, adding the end marker.
pub(crate) fn assemble(header: Vec<u8>, records: &[Vec<u8>]) -> Vec<u8> {
    let mut out = header;
    for r in records {
        out.extend_from_slice(r);
    }
    out.push(KIND_END);
    out
}

/// Bytes the end marker takes.
pub(crate) const END_LEN: usize = 1;

/// Encodes `record`, dropping trailing properties until it fits `max_len`; `None` if nothing
/// useful fits (an update needs a property or a clear). Returns the bytes and what was kept.
pub(crate) fn encode_within(record: &Record, max_len: usize) -> Option<(Vec<u8>, Record)> {
    let (fixed, props) = fixed_part(record);
    let keep = props_that_fit(fixed.len(), props, max_len)?;
    if let Record::Update { cleared, .. } = record
        && keep == 0
        && cleared.is_empty()
    {
        return None;
    }
    let kept = with_props(record, keep);
    Some((encode_record(&kept), kept))
}

/// A spawn with no properties, whatever its size: sent alone when even that doesn't fit an
/// empty packet (a long archetype on a small budget), so the entity still arrives.
pub(crate) fn bare_spawn(record: &Record) -> Option<(Vec<u8>, Record)> {
    let Record::Spawn { .. } = record else {
        return None;
    };
    let kept = with_props(record, 0);
    Some((encode_record(&kept), kept))
}

/// Encodes a whole record.
pub(crate) fn encode_record(record: &Record) -> Vec<u8> {
    let (mut bytes, props) = fixed_part(record);
    if let Some(props) = props {
        let mut w = BitWriter::new();
        w.write_varint(props.len() as u64);
        for p in props {
            write_prop(&mut w, p);
        }
        bytes.extend_from_slice(&w.finish());
    }
    bytes
}

fn fixed_part(record: &Record) -> (Vec<u8>, Option<&[PropValue]>) {
    let mut w = BitWriter::new();
    let props = match record {
        Record::Spawn {
            id,
            archetype,
            props,
        } => {
            w.write_bytes(&[KIND_SPAWN]);
            w.write_varint(u64::from(id.0));
            w.write_varint(archetype.len() as u64);
            w.write_bytes(archetype.as_bytes());
            Some(props.as_slice())
        }
        Record::Update { id, props, cleared } if cleared.is_empty() => {
            w.write_bytes(&[KIND_UPDATE]);
            w.write_varint(u64::from(id.0));
            Some(props.as_slice())
        }
        Record::Update { id, props, cleared } => {
            w.write_bytes(&[KIND_UPDATE_CLEARING]);
            w.write_varint(u64::from(id.0));
            w.write_varint(cleared.len() as u64);
            for c in cleared {
                w.write_varint(u64::from(c.0));
            }
            Some(props.as_slice())
        }
        Record::Despawn { id } => {
            w.write_bytes(&[KIND_DESPAWN]);
            w.write_varint(u64::from(id.0));
            None
        }
    };
    (w.finish(), props)
}

/// Bytes one property takes in a record.
pub(crate) fn prop_len(p: &PropValue) -> usize {
    let len = if p.packed {
        0
    } else {
        varint_len(p.wire.len() as u64)
    };
    varint_len(u64::from(p.id.0)) + len + p.wire.len()
}

fn props_that_fit(fixed: usize, props: Option<&[PropValue]>, max_len: usize) -> Option<usize> {
    let Some(props) = props else {
        return (fixed <= max_len).then_some(0);
    };
    let mut body = 0usize;
    let mut best = None;
    for k in 0..=props.len() {
        if k > 0 {
            body += prop_len(&props[k - 1]);
        }
        if fixed + varint_len(k as u64) + body > max_len {
            break;
        }
        best = Some(k);
    }
    best
}

fn with_props(record: &Record, keep: usize) -> Record {
    match record {
        Record::Spawn {
            id,
            archetype,
            props,
        } => Record::Spawn {
            id: *id,
            archetype: archetype.clone(),
            props: props[..keep].to_vec(),
        },
        Record::Update { id, props, cleared } => Record::Update {
            id: *id,
            props: props[..keep].to_vec(),
            cleared: cleared.clone(),
        },
        Record::Despawn { id } => Record::Despawn { id: *id },
    }
}

fn write_prop(w: &mut BitWriter, p: &PropValue) {
    w.write_varint(u64::from(p.id.0));
    if !p.packed {
        w.write_varint(p.wire.len() as u64);
    }
    w.write_bytes(&p.wire);
}

/// Decodes a packet, unpacking values by `rules`; never panics, and refuses trailing bytes
/// after the end marker.
pub(crate) fn decode(bytes: &[u8], rules: &RuleTable) -> Result<Packet, WireError> {
    let mut r = BitReader::new(bytes);
    let version = read_u8(&mut r)?;
    if version != FORMAT_VERSION {
        return Err(WireError::Invalid(format!(
            "packet format version {version}, expected {FORMAT_VERSION}"
        )));
    }
    let sequence = r.read_varint()?;
    let tick = r.read_varint()?;
    let records = read_records(&mut r, rules)?;
    if r.remaining_bits() != 0 {
        return Err(WireError::Invalid(format!(
            "{} trailing bits after the end marker",
            r.remaining_bits()
        )));
    }
    Ok(Packet {
        sequence,
        tick,
        records,
    })
}

fn read_records(r: &mut BitReader<'_>, rules: &RuleTable) -> Result<Vec<Record>, WireError> {
    let mut records = Vec::new();
    loop {
        let record = match read_u8(r)? {
            KIND_END => return Ok(records),
            KIND_SPAWN => read_spawn(r, rules)?,
            KIND_UPDATE => Record::Update {
                id: read_net_id(r)?,
                props: read_props(r, rules)?,
                cleared: Vec::new(),
            },
            KIND_UPDATE_CLEARING => read_clearing_update(r, rules)?,
            KIND_DESPAWN => Record::Despawn {
                id: read_net_id(r)?,
            },
            other => {
                return Err(WireError::Invalid(format!("unknown record kind {other}")));
            }
        };
        records.push(record);
    }
}

fn read_clearing_update(r: &mut BitReader<'_>, rules: &RuleTable) -> Result<Record, WireError> {
    let id = read_net_id(r)?;
    let count = r.read_varint()?;
    let mut cleared = Vec::new();
    for _ in 0..count {
        cleared.push(read_property_id(r)?);
    }
    let props = read_props(r, rules)?;
    Ok(Record::Update { id, props, cleared })
}

fn read_spawn(r: &mut BitReader<'_>, rules: &RuleTable) -> Result<Record, WireError> {
    let id = read_net_id(r)?;
    let len = read_len(r)?;
    if len > MAX_ARCHETYPE_BYTES {
        return Err(WireError::Invalid(format!(
            "a {len}-byte archetype is over the {MAX_ARCHETYPE_BYTES}-byte limit"
        )));
    }
    let archetype = String::from_utf8(r.read_bytes(len)?)
        .map_err(|_| WireError::Invalid("archetype is not UTF-8".into()))?;
    let props = read_props(r, rules)?;
    Ok(Record::Spawn {
        id,
        archetype,
        props,
    })
}

fn read_props(r: &mut BitReader<'_>, rules: &RuleTable) -> Result<Vec<PropValue>, WireError> {
    let count = r.read_varint()?;
    let mut props = Vec::new();
    for _ in 0..count {
        let id = read_property_id(r)?;
        let value = match rules.read_packed(id, r)? {
            Some(value) => value,
            None => {
                let len = read_len(r)?;
                Bytes::from(r.read_bytes(len)?)
            }
        };
        props.push(PropValue::plain(id, value));
    }
    Ok(props)
}

fn read_u8(r: &mut BitReader<'_>) -> Result<u8, WireError> {
    let b = r.read_bytes(1)?;
    Ok(b[0])
}

fn read_net_id(r: &mut BitReader<'_>) -> Result<NetId, WireError> {
    let v = r.read_varint()?;
    u32::try_from(v)
        .map(NetId)
        .map_err(|_| WireError::Invalid(format!("net id {v} is above u32")))
}

fn read_property_id(r: &mut BitReader<'_>) -> Result<PropertyId, WireError> {
    let v = r.read_varint()?;
    u16::try_from(v)
        .map(PropertyId)
        .map_err(|_| WireError::Invalid(format!("property id {v} is above u16")))
}

fn read_len(r: &mut BitReader<'_>) -> Result<usize, WireError> {
    let v = r.read_varint()?;
    let len = usize::try_from(v).map_err(|_| WireError::Invalid(format!("length {v}")))?;
    if len.saturating_mul(8) > r.remaining_bits() {
        return Err(WireError::Truncated {
            needed: len.saturating_mul(8) - r.remaining_bits(),
        });
    }
    Ok(len)
}
