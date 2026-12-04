//! Godot's per-object collision masks → the engine's per-layer collision pairs.
//!
//! Godot collides two objects when either's mask has the other's layer. The engine decides
//! per pair of layers, so every object's mask becomes pairs of its layer with each masked
//! layer; objects that share a layer but not a mask are reported.

use std::collections::{BTreeMap, BTreeSet};

use concordia_interchange::{ReportCategory, ReportEntry, Severity, SourceRef};

use super::scene::entry;
use super::view::CollisionBits;

/// The engine's layer count.
const ENGINE_LAYERS: u32 = 16;

/// The colliding layer pairs (engine indices, `[low, high]`, sorted) and entries about what
/// could not carry over.
pub(crate) fn layer_pairs(
    objects: &[(SourceRef, CollisionBits)],
) -> (Vec<[u32; 2]>, Vec<ReportEntry>) {
    let mut pairs = BTreeSet::new();
    let mut entries = Vec::new();
    let mut masks: BTreeMap<u32, (u32, &SourceRef)> = BTreeMap::new();
    for (at, bits) in objects {
        let layer = if bits.layer == 0 {
            0
        } else {
            bits.layer.trailing_zeros()
        };
        for m in (0..32).filter(|m| bits.mask & (1 << m) != 0) {
            if m >= ENGINE_LAYERS || layer >= ENGINE_LAYERS {
                entries.push(entry(
                    Severity::Approximated,
                    ReportCategory::Physics,
                    with_path(at, "collision_mask"),
                    "collision_mask",
                    format!("Godot layer {} is beyond the engine's {ENGINE_LAYERS}; the pair is not kept", m.max(layer) + 1),
                ));
                continue;
            }
            pairs.insert([layer.min(m), layer.max(m)]);
        }
        match masks.get(&layer) {
            None => {
                masks.insert(layer, (bits.mask, at));
            }
            Some((mask, first)) if *mask != bits.mask => entries.push(entry(
                Severity::Approximated,
                ReportCategory::Physics,
                with_path(at, "collision_mask"),
                "collision_mask",
                format!(
                    "its mask {:#b} differs from {:#b} on {} (same layer); engine layers collide by \
                     pair, so their masks are merged",
                    bits.mask, mask, first.object
                ),
            )),
            Some(_) => {}
        }
    }
    (pairs.into_iter().collect(), entries)
}

fn with_path(at: &SourceRef, property: &str) -> SourceRef {
    SourceRef {
        property_path: property.to_owned(),
        ..at.clone()
    }
}
