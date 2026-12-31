//! Per-instance material data (M21 21.10, ADR-0440 point 3): each draw whose material reads it
//! gets a block (its custom data, then its per-instance parameters, resolved against the
//! material's defaults) appended to the frame's material rows. The instance row's `motion.z`
//! carries the block's row + 1 above its dynamic bit, so draws still batch by material and mesh.

use std::collections::BTreeSet;
use std::hash::{Hash, Hasher};

use concordia_assets::{AssetRef, instance_block};
use concordia_core::id::EntityId;

use concordia_material_graph::ShaderProgram;

use crate::extract::DrawItem;
use crate::kinds::PerKind;
use crate::programs::Programs;

/// The bytes of one `uint4` row.
const ROW_BYTES: usize = 16;

/// Appends each draw's block (in `order`) to `materials` and returns each one's code for the
/// instance row (`(row + 1) << 1`, 0 without one).
pub(crate) fn append_blocks<'a>(
    programs: &PerKind<'_, Option<&ShaderProgram>>,
    draws: impl Iterator<Item = (usize, &'a DrawItem)>,
    materials: &mut Vec<u8>,
) -> Vec<u32> {
    debug_assert_eq!(materials.len() % ROW_BYTES, 0);
    draws
        .map(|(item, draw)| {
            let Some(program) = programs[item] else {
                return 0;
            };
            let row = (materials.len() / ROW_BYTES) as u32;
            for v in instance_block(draw.params.as_deref(), program) {
                v.iter()
                    .for_each(|x| materials.extend_from_slice(&x.to_le_bytes()));
            }
            row.saturating_add(1) << 1
        })
        .collect()
}

/// Hashes `draw`'s block into a caster's shape, so a changed value that moves its mask or offset
/// redraws its cached shadow pages.
pub(crate) fn hash_block(programs: &Programs, draw: &DrawItem, h: &mut impl std::hash::Hasher) {
    let Some(program) = programs.per_instance(&draw.material) else {
        return;
    };
    for v in instance_block(draw.params.as_deref(), program) {
        v.iter().for_each(|x| h.write_u32(x.to_bits()));
    }
}

/// Hashes `draw`'s material and its `MaterialParams` (names and value bits): what its captured
/// look depends on (the GI surface cache recaptures when it changes).
pub(crate) fn look_hash(draw: &DrawItem) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    draw.material.hash(&mut h);
    if let Some(p) = &draw.params {
        p.custom.iter().for_each(|x| h.write_u32(x.to_bits()));
        for (name, value) in &p.values {
            name.hash(&mut h);
            value
                .components()
                .iter()
                .for_each(|x| h.write_u32(x.to_bits()));
        }
    }
    h.finish()
}

/// Logs once per entity, material and problem each `MaterialParams` value that doesn't land on
/// its material (its default is drawn instead).
pub(crate) fn report_problems<'a>(
    programs: &Programs,
    draws: impl Iterator<Item = &'a DrawItem>,
    reported: &mut BTreeSet<(EntityId, AssetRef, String)>,
) {
    for draw in draws.filter(|d| !d.instanced) {
        let Some(params) = &draw.params else {
            continue;
        };
        for problem in params.problems(programs.shader(&draw.material)) {
            let message = problem.to_string();
            if reported.insert((draw.entity, draw.material.clone(), message.clone())) {
                tracing::warn!(target: "concordia::render", entity = %draw.entity, material = %draw.material, %message, "MaterialParams value ignored; the material's default is drawn");
            }
        }
    }
}
