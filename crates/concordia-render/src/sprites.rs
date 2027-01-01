//! Billboards and 3D text in the renderer (M21 21.19, ADR-0444): each frame the extracted sprites
//! become ordinary draws facing that frame's camera (`concordia_render_types::sprite`), so they
//! are culled, sorted with the other translucents, shaded and shadowed like any mesh. Glyph meshes
//! and atlas pages are generated assets; ones no frame has drawn for a while are forgotten.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use concordia_assets::{AssetRef, Mobility};
use concordia_core::id::EntityId;
use concordia_render_types::generated::GeneratedAssets;
use concordia_render_types::sprite::{SpriteDraw, SpriteView, Sprites, TextLayout};

use crate::{CameraView, DrawItem, DrawKind, Projection, RenderWorld};

/// Frames a generated mesh or texture stays on the GPU after its last use.
const KEEP_FRAMES: u64 = 120;

/// The renderer's sprite state: the text layout, and when each generated asset was last drawn.
#[derive(Default)]
pub(crate) struct SpriteFrames {
    /// Shapes 3D text (none: text is skipped, with a warning).
    pub(crate) layout: Option<Arc<dyn TextLayout>>,
    last_used: BTreeMap<AssetRef, u64>,
    frame: u64,
    warned: BTreeSet<EntityId>,
}

impl SpriteFrames {
    /// `world` with its sprites drawn facing `view`, and the assets they generate.
    pub(crate) fn place<'a>(
        &mut self,
        mut world: Cow<'a, RenderWorld>,
        view: &CameraView,
    ) -> (Cow<'a, RenderWorld>, GeneratedAssets) {
        self.frame += 1;
        if world.sprites.is_empty() {
            return (world, GeneratedAssets::default());
        }
        let facing = SpriteView {
            camera: view.world,
            perspective: matches!(view.camera.projection, Projection::Perspective { .. }),
        };
        let mut sprites = Sprites::default();
        for item in &world.sprites {
            if let Err(e) = sprites.add(item, &facing, self.layout.as_deref())
                && self.warned.insert(item.entity)
            {
                tracing::warn!(target: "concordia::render", entity = %item.entity, error = %e, "billboard or 3D text not drawn");
            }
        }
        for reference in sprites.generated.held_refs() {
            self.last_used.insert(reference.clone(), self.frame);
        }
        let drawn = sprites.draws.into_iter().map(draw_item);
        world.to_mut().draws.extend(drawn);
        (world, sprites.generated)
    }

    /// Generated meshes and textures no frame drew for [`KEEP_FRAMES`] frames (to forget).
    pub(crate) fn stale(&mut self) -> Vec<AssetRef> {
        let now = self.frame;
        let (stale, kept) = std::mem::take(&mut self.last_used)
            .into_iter()
            .partition(|(_, last)| now.saturating_sub(*last) > KEEP_FRAMES);
        self.last_used = kept;
        stale.into_keys().collect()
    }
}

/// A sprite draw as the renderer's draw: unskinned, movable, never decaled (as Unreal's sprites).
fn draw_item(d: SpriteDraw) -> DrawItem {
    DrawItem {
        entity: d.entity,
        world: d.world,
        kind: Arc::new(DrawKind {
            mesh: d.mesh,
            material: d.material,
            cast_shadows: d.cast_shadows,
            mobility: Mobility::Movable,
            representation: None,
            params: None,
            receives_decals: false,
            lod_bias: 1.0,
            cull: None,
        }),
        skin: None,
        represented_by: None,
        instanced: false,
        sim_lod: None,
        cloth: None,
        instance: None,
    }
}
