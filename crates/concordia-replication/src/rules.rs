//! The quantize rule of each property, shared by the server and its clients, so quantized values
//! travel bit-packed (M22 22.2d).

use std::collections::BTreeMap;

use bytes::Bytes;
use concordia_net_wire::{BitReader, BitWriter, Quantize, codec};

use crate::{PropertyId, ReplicationError};

/// `PropertyId` to quantize rule. Without an entry (or with `Exact`) a value travels as its
/// length-prefixed canonical bytes; with a rule it travels bit-packed by `codec::encode_value`,
/// padded to a byte and without a length (the rule makes it self-delimiting).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RuleTable {
    rules: BTreeMap<PropertyId, Quantize>,
}

impl RuleTable {
    /// A table of `rules`; errors on an invalid rule or a property listed twice.
    pub fn new(
        rules: impl IntoIterator<Item = (PropertyId, Quantize)>,
    ) -> Result<Self, ReplicationError> {
        let mut table = BTreeMap::new();
        for (id, rule) in rules {
            rule.validate()?;
            if table.insert(id, rule).is_some() {
                return Err(ReplicationError::Invalid(format!(
                    "the rule table lists {id:?} twice"
                )));
            }
        }
        Ok(Self { rules: table })
    }

    /// The packing rule of `id`, if it has one other than `Exact`.
    pub fn packed(&self, id: PropertyId) -> Option<Quantize> {
        self.rules.get(&id).copied().filter(|r| !r.is_exact())
    }

    /// The rule listed for `id`, if any.
    pub fn get(&self, id: PropertyId) -> Option<Quantize> {
        self.rules.get(&id).copied()
    }

    /// Number of listed properties.
    pub fn len(&self) -> usize {
        self.rules.len()
    }

    /// True if nothing is listed.
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// The bytes that travel for `id`'s (already quantized) canonical `value` (packed or not).
    /// True when they are bit-packed.
    pub(crate) fn pack(
        &self,
        id: PropertyId,
        value: &Bytes,
    ) -> Result<(Bytes, bool), ReplicationError> {
        let Some(rule) = self.packed(id) else {
            return Ok((value.clone(), false));
        };
        let mut w = BitWriter::new();
        codec::encode_value(&mut w, value, rule)?;
        Ok((Bytes::from(w.finish()), true))
    }

    /// Reads `id`'s packed value from `r` (then skips the padding to the next byte), as
    /// canonical bytes; `None` if `id` travels length-prefixed instead.
    pub(crate) fn read_packed(
        &self,
        id: PropertyId,
        r: &mut BitReader<'_>,
    ) -> Result<Option<Bytes>, concordia_net_wire::WireError> {
        let Some(rule) = self.packed(id) else {
            return Ok(None);
        };
        let value = codec::decode_value(r, rule)?;
        let pad = (r.remaining_bits() % 8) as u32;
        r.read_bits(pad)?;
        Ok(Some(Bytes::from(value)))
    }
}
