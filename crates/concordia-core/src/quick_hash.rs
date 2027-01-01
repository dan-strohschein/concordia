//! A fast hash for maps whose keys no outsider chooses (entity ids, grid cells).

use std::hash::{BuildHasherDefault, Hasher};

/// A `HashMap` hashed by [`QuickHasher`]. Its iteration order means nothing, as any map's.
pub type QuickMap<K, V> = std::collections::HashMap<K, V, BuildHasherDefault<QuickHasher>>;

/// An odd constant with well-spread bits: 2⁶⁴ over the golden ratio.
const SPREAD: u64 = 0x9E37_79B9_7F4A_7C15;

/// Multiplies and folds eight bytes at a time. Not for untrusted keys: collisions are easy to make.
#[derive(Debug, Clone, Copy, Default)]
pub struct QuickHasher(u64);

impl QuickHasher {
    fn mix(&mut self, word: u64) {
        let wide = u128::from(self.0 ^ word ^ SPREAD) * u128::from(SPREAD);
        self.0 = (wide as u64) ^ (wide >> 64) as u64;
    }
}

impl Hasher for QuickHasher {
    fn write(&mut self, bytes: &[u8]) {
        for part in bytes.chunks(8) {
            let mut word = [0; 8];
            word[..part.len()].copy_from_slice(part);
            self.mix(u64::from_le_bytes(word));
        }
    }

    fn write_i32(&mut self, n: i32) {
        self.mix(u64::from(n.cast_unsigned()));
    }

    fn write_usize(&mut self, n: usize) {
        self.mix(n as u64);
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::hash::{BuildHasher, BuildHasherDefault};

    #[test]
    fn neighbouring_cells_spread_over_a_maps_buckets() {
        // A map of 2^14 buckets takes the low 14 bits. Random keys would fill
        // 1 - 1/e^(10,000 / 16,384) = 46% of them; a poor hash fills far fewer.
        let build = BuildHasherDefault::<QuickHasher>::default();
        let cells = (-50..50).flat_map(|x| (-50..50).map(move |z| (x, z)));
        let buckets: HashSet<u64> = cells
            .map(|c: (i32, i32)| build.hash_one(c) % 16_384)
            .collect();
        assert!(buckets.len() > 16_384 * 40 / 100, "{}", buckets.len());
    }
}
