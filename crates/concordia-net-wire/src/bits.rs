//! Bit-level writing and reading, least significant bit first.

use crate::WireError;

/// Appends values bit by bit; [`BitWriter::finish`] pads the last byte with zeros.
#[derive(Debug, Default, Clone)]
pub struct BitWriter {
    bytes: Vec<u8>,
    bits: usize,
}

impl BitWriter {
    /// An empty writer.
    pub fn new() -> Self {
        Self::default()
    }

    /// Writes the low `count` bits of `value` (`count` at most 64).
    pub fn write_bits(&mut self, value: u64, count: u32) -> Result<(), WireError> {
        if count > 64 {
            return Err(WireError::Invalid(format!("{count} bits is more than 64")));
        }
        for i in 0..count {
            self.push_bit((value >> i) & 1 == 1);
        }
        Ok(())
    }

    /// Writes one bit.
    pub fn write_bool(&mut self, value: bool) {
        self.push_bit(value);
    }

    /// Writes whole bytes, bit-aligned to the current position.
    pub fn write_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.push_byte(b);
        }
    }

    /// Writes an unsigned integer in 7-bit groups (small numbers take one byte).
    pub fn write_varint(&mut self, mut value: u64) {
        loop {
            let group = (value & 0x7f) as u8;
            value >>= 7;
            let more = value != 0;
            self.push_byte(group | if more { 0x80 } else { 0 });
            if !more {
                break;
            }
        }
    }

    /// Bits written so far.
    pub fn bit_len(&self) -> usize {
        self.bits
    }

    /// The bytes, with the last one zero-padded.
    pub fn finish(self) -> Vec<u8> {
        self.bytes
    }

    fn push_byte(&mut self, b: u8) {
        for i in 0..8 {
            self.push_bit((b >> i) & 1 == 1);
        }
    }

    fn push_bit(&mut self, bit: bool) {
        if self.bits.is_multiple_of(8) {
            self.bytes.push(0);
        }
        if bit {
            let last = self.bytes.len() - 1;
            self.bytes[last] |= 1 << (self.bits % 8);
        }
        self.bits += 1;
    }
}

/// Reads what a [`BitWriter`] wrote, in the same order.
#[derive(Debug, Clone)]
pub struct BitReader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> BitReader<'a> {
    /// A reader at the start of `bytes`.
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    /// Reads `count` bits (at most 64) into the low bits of the result.
    pub fn read_bits(&mut self, count: u32) -> Result<u64, WireError> {
        if count > 64 {
            return Err(WireError::Invalid(format!("{count} bits is more than 64")));
        }
        self.need(count as usize)?;
        let mut value = 0u64;
        for i in 0..count {
            if self.take_bit() {
                value |= 1 << i;
            }
        }
        Ok(value)
    }

    /// Reads one bit.
    pub fn read_bool(&mut self) -> Result<bool, WireError> {
        self.need(1)?;
        Ok(self.take_bit())
    }

    /// Reads `len` whole bytes.
    pub fn read_bytes(&mut self, len: usize) -> Result<Vec<u8>, WireError> {
        self.need(len.saturating_mul(8))?;
        Ok((0..len).map(|_| self.take_byte()).collect())
    }

    /// Reads a [`BitWriter::write_varint`] value; refuses more than ten groups.
    pub fn read_varint(&mut self) -> Result<u64, WireError> {
        let mut value = 0u64;
        for group in 0..10 {
            self.need(8)?;
            let b = self.take_byte();
            value |= u64::from(b & 0x7f) << (7 * group);
            if b & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(WireError::Invalid("varint longer than ten groups".into()))
    }

    /// Bits not yet read (including the last byte's padding).
    pub fn remaining_bits(&self) -> usize {
        self.bytes.len() * 8 - self.pos
    }

    fn need(&self, bits: usize) -> Result<(), WireError> {
        let left = self.remaining_bits();
        if bits > left {
            return Err(WireError::Truncated {
                needed: bits - left,
            });
        }
        Ok(())
    }

    fn take_byte(&mut self) -> u8 {
        let mut b = 0u8;
        for i in 0..8 {
            if self.take_bit() {
                b |= 1 << i;
            }
        }
        b
    }

    fn take_bit(&mut self) -> bool {
        debug_assert!(self.pos < self.bytes.len() * 8);
        let bit = (self.bytes[self.pos / 8] >> (self.pos % 8)) & 1 == 1;
        self.pos += 1;
        bit
    }
}
