//! Welding: vertices at the same position become one (imports split them along seams).

use std::collections::HashMap;

/// Welded positions, and where each original vertex went.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Welded {
    /// The distinct positions, in order of first occurrence.
    pub positions: Vec<[f32; 3]>,
    /// For each original vertex, its index in `positions`.
    pub remap: Vec<u32>,
}

/// `positions` with bit-identical points merged (-0 and 0 are one), first occurrence first.
pub fn weld_positions(positions: &[[f32; 3]]) -> Welded {
    let mut index: HashMap<[u32; 3], u32> = HashMap::new();
    let mut out = Welded::default();
    for p in positions {
        let key = p.map(|v| if v == 0.0 { 0 } else { v.to_bits() });
        let at = *index.entry(key).or_insert_with(|| {
            out.positions.push(*p);
            (out.positions.len() - 1) as u32
        });
        out.remap.push(at);
    }
    out
}
