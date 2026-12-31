//! Representation LOD (M2 phase 2.4b.2, ADR-0076, author decision E2): how far an entity is from
//! the camera drawing a frame picks whether it is drawn in full, as a cheaper unskinned mesh, or
//! not at all. Presentation-only: chosen per frame, never stored, never hashed. Concepts from
//! Unreal's public Mass representation documentation only (ADR-0067).

use concordia_core::math::Vec3;
pub use concordia_render_types::Representation;

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use concordia_core::id::EntityId;

use crate::{DrawItem, DrawKind, RenderWorld, SkinView};

/// How it is drawn `distance` meters from the camera (an invalid one is drawn full).
fn choose(representation: &Representation, distance: f32) -> Drawn {
    if representation.validate().is_err() {
        Drawn::Full
    } else if distance >= representation.hidden_from {
        Drawn::Hidden
    } else if distance >= representation.instanced_from && representation.instanced.is_some() {
        Drawn::Instanced
    } else {
        Drawn::Full
    }
}

/// One frame's choice for a draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Drawn {
    Full,
    Instanced,
    Hidden,
}

impl RenderWorld {
    /// This world as a camera at `eye` draws it: each draw full, instanced or hidden, and joint
    /// palettes only for draws still skinned.
    pub fn represented(&self, eye: Vec3) -> RenderWorld {
        let mut kinds = HashMap::new();
        let draws: Vec<DrawItem> = self
            .draws
            .iter()
            .filter_map(|draw| self.draw_from(draw, eye, &mut kinds))
            .collect();
        let mut out = RenderWorld {
            draws,
            lights: self.lights.clone(),
            punctual: self.punctual.clone(),
            environment: self.environment.clone(),
            fog: self.fog.clone(),
            height_fog: self.height_fog.clone(),
            cameras: self.cameras.clone(),
            poses: self.poses.clone(),
            skins: Vec::new(),
            pieces: self.pieces.clone(),
            effects: self.effects.clone(),
            decals: self.decals.clone(),
            fog_volumes: self.fog_volumes.clone(),
            time: self.time,
            sprites: self.sprites.clone(),
            instanced: self.instanced.clone(),
            instance_clusters: Vec::new(),
        };
        out.build_skins();
        out
    }

    /// `draw` as seen from `eye`, or `None` when hidden (or a part its owner's cheap mesh replaces).
    /// `kinds` holds the cheap kinds made so far, by the kind each stands in for.
    fn draw_from(
        &self,
        draw: &DrawItem,
        eye: Vec3,
        kinds: &mut HashMap<*const DrawKind, Arc<DrawKind>>,
    ) -> Option<DrawItem> {
        let (Some(by), Some(representation)) = (&draw.represented_by, &draw.representation) else {
            return Some(draw.clone());
        };
        let distance = self.position_of(*by, draw).distance(eye);
        match choose(representation, distance) {
            Drawn::Full => Some(draw.clone()),
            Drawn::Hidden => None,
            Drawn::Instanced if *by != draw.entity => None,
            Drawn::Instanced => {
                let cheap = representation.instanced.as_ref()?;
                let kind = kinds.entry(Arc::as_ptr(&draw.kind)).or_insert_with(|| {
                    Arc::new(DrawKind {
                        mesh: cheap.mesh.clone(),
                        material: cheap.material.clone(),
                        cast_shadows: cheap.cast_shadows,
                        mobility: cheap.mobility,
                        ..(*draw.kind).clone()
                    })
                });
                Some(DrawItem {
                    kind: kind.clone(),
                    skin: None,
                    instanced: true,
                    cloth: None,
                    ..draw.clone()
                })
            }
        }
    }

    /// Where `by` is: `draw`'s own position, else `by`'s pose's or draw's, else `draw`'s.
    fn position_of(&self, by: EntityId, draw: &DrawItem) -> Vec3 {
        if by == draw.entity {
            return draw.world.w_axis.truncate();
        }
        let pose = self.poses.binary_search_by_key(&by, |p| p.entity).ok();
        let matrix = match pose {
            Some(i) => self.poses[i].world,
            None => self
                .draws
                .binary_search_by_key(&by, |d| d.entity)
                .map_or(draw.world, |i| self.draws[i].world),
        };
        matrix.w_axis.truncate()
    }

    /// Palettes for the poses and pieces that still deform a draw; draws whose pose doesn't fit
    /// its skeleton use their bind mesh.
    fn build_skins(&mut self) {
        let needed: BTreeSet<EntityId> = self.draws.iter().filter_map(|d| d.skin).collect();
        self.skins = self
            .poses
            .iter()
            .filter(|p| needed.contains(&p.entity))
            .filter_map(SkinView::of)
            .chain(
                self.pieces
                    .iter()
                    .filter(|p| needed.contains(&p.entity))
                    .cloned(),
            )
            .collect();
        self.skins.sort_by_key(|s| s.entity);
        let skins = &self.skins;
        for draw in &mut self.draws {
            if let Some(owner) = draw.skin
                && skins.binary_search_by_key(&owner, |s| s.entity).is_err()
            {
                draw.skin = None;
            }
        }
    }
}
