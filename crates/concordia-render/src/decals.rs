//! Decals in the frame (M21 21.18, ADR-0441 7): clustered forward decals (id Software's Doom 2016
//! talk) with Unreal's decal semantics. Each frame's decals are sorted by order, packed as
//! `decal.slang` rows and binned into the light grid's froxels by the light culler (a second
//! dispatch over their bounding spheres); the forward pass applies a fragment's cluster's decals,
//! in order, to its closures before lighting. A frame without decals uploads and dispatches nothing.

use std::collections::{BTreeMap, BTreeSet};

use concordia_assets::{AssetRef, Material};
use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Vec3, Vec4};
use concordia_render_types::{DECAL_ROWS, DecalProjector};

use crate::cluster::LightBounds;
use crate::frame::push_rows;
use crate::{DecalView, RenderWorld};

/// The most decals one frame draws (the rest are dropped, in order, and counted).
pub(crate) const MAX_DECALS: usize = 4096;

/// One frame's decals as the GPU reads them.
#[derive(Debug, Default)]
pub(crate) struct DecalFrame {
    /// [`DECAL_ROWS`] `float4` rows per decal, lowest order first.
    pub(crate) rows: Vec<u8>,
    /// Their view-space bounding spheres, in the same order.
    pub(crate) bounds: Vec<LightBounds>,
    /// Decals beyond [`MAX_DECALS`] (not drawn).
    pub(crate) dropped: usize,
}

impl DecalFrame {
    /// How many decals it holds.
    pub(crate) fn len(&self) -> usize {
        self.bounds.len()
    }

    /// Whether it holds none.
    pub(crate) fn is_empty(&self) -> bool {
        self.bounds.is_empty()
    }
}

/// What a frame's packing needs: its materials, their first rows, the camera and the budget.
pub(crate) struct DecalInputs<'a> {
    pub(crate) materials: &'a BTreeMap<AssetRef, Material>,
    pub(crate) rows: &'a BTreeMap<AssetRef, u32>,
    pub(crate) view: &'a Mat4,
    pub(crate) eye: Vec3,
    pub(crate) max: usize,
}

/// `world`'s drawable decals sorted by (order, entity), packed; decals refused (a material that
/// isn't a decal material, an invalid box) are logged once per entity into `refused`.
pub(crate) fn pack(
    world: &RenderWorld,
    inputs: &DecalInputs<'_>,
    refused: &mut BTreeSet<EntityId>,
) -> DecalFrame {
    let mut drawn: Vec<(&DecalView, DecalProjector, u32)> = world
        .decals
        .iter()
        .filter_map(|d| match placed(d, inputs) {
            Ok(p) => Some(p),
            Err(why) => {
                if refused.insert(d.entity) {
                    tracing::warn!(target: "concordia::render", entity = %d.entity, why, "decal not drawn");
                }
                None
            }
        })
        .collect();
    drawn.sort_by_key(|(d, ..)| (d.decal.sort_order, d.entity));
    let mut out = DecalFrame {
        dropped: drawn.len().saturating_sub(inputs.max),
        ..DecalFrame::default()
    };
    for (d, projector, row) in drawn.into_iter().take(inputs.max) {
        let rows = projector.rows(&d.decal, inputs.eye, row);
        push_rows(&mut out.rows, &rows.map(Vec4::from_array));
        out.bounds.push(LightBounds {
            center: inputs.view.transform_point3(projector.centre),
            radius: projector.radius,
        });
    }
    debug_assert_eq!(out.rows.len(), out.len() * DECAL_ROWS * 16);
    out
}

/// `d`'s projector and its material's first row, or why it isn't drawn.
fn placed<'a>(
    d: &'a DecalView,
    inputs: &DecalInputs<'_>,
) -> Result<(&'a DecalView, DecalProjector, u32), String> {
    let material = &d.decal.material;
    if !inputs
        .materials
        .get(material)
        .is_some_and(Material::is_decal)
    {
        return Err(format!(
            "{material} is not a decal material (domain: Decal)"
        ));
    }
    let row = *inputs
        .rows
        .get(material)
        .ok_or_else(|| format!("{material} has no rows this frame"))?;
    d.decal.validate()?;
    let projector = DecalProjector::new(d.world, &d.decal)
        .ok_or_else(|| "its box is degenerate (a zero scale)".to_owned())?;
    Ok((d, projector, row))
}

#[cfg(test)]
mod tests {
    use super::*;
    use concordia_assets::MaterialDomain;
    use concordia_core::id::{DeterministicIdGen, IdSource};
    use concordia_render_types::Decal;

    fn material(domain: MaterialDomain) -> Material {
        Material {
            domain,
            ..Material::default()
        }
    }

    fn view(entity: EntityId, x: f32, order: i32, material: &AssetRef) -> DecalView {
        DecalView {
            entity,
            world: Mat4::from_translation(Vec3::new(x, 0.0, 0.0)),
            decal: Decal {
                material: material.clone(),
                sort_order: order,
                ..Decal::default()
            },
        }
    }

    #[test]
    fn decals_pack_in_order_and_refuse_surface_materials() {
        let mut ids = DeterministicIdGen::new(7);
        let (a, b, c) = (
            ids.next_id().unwrap(),
            ids.next_id().unwrap(),
            ids.next_id().unwrap(),
        );
        let decal_ref = crate::MemoryAssets::reference("material", "decal");
        let surface_ref = crate::MemoryAssets::reference("material", "surface");
        let materials = BTreeMap::from([
            (decal_ref.clone(), material(MaterialDomain::Decal)),
            (surface_ref.clone(), material(MaterialDomain::Surface)),
        ]);
        let rows = BTreeMap::from([(decal_ref.clone(), 12), (surface_ref.clone(), 0)]);
        let world = RenderWorld {
            decals: vec![
                view(a, 1.0, 5, &decal_ref),
                view(b, 2.0, -1, &decal_ref),
                view(c, 3.0, 0, &surface_ref),
            ],
            ..RenderWorld::default()
        };
        let inputs = DecalInputs {
            materials: &materials,
            rows: &rows,
            view: &Mat4::IDENTITY,
            eye: Vec3::ZERO,
            max: MAX_DECALS,
        };
        let mut refused = BTreeSet::new();
        let frame = pack(&world, &inputs, &mut refused);
        assert_eq!(refused, BTreeSet::from([c]));
        assert_eq!(frame.len(), 2);
        let centres: Vec<f32> = frame.bounds.iter().map(|b| b.center.x).collect();
        assert_eq!(centres, [2.0, 1.0], "lowest order first");
        let word = |decal: usize| {
            let at = (decal * DECAL_ROWS + 5) * 16 + 8;
            u32::from_le_bytes(frame.rows[at..at + 4].try_into().unwrap())
        };
        assert_eq!(word(0), 12, "the material's first row");
        let capped = pack(&world, &DecalInputs { max: 1, ..inputs }, &mut refused);
        assert_eq!((capped.len(), capped.dropped), (1, 1));
    }
}
