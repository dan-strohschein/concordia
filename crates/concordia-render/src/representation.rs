//! Representation LOD (M2 phase 2.4b.2, ADR-0076, author decision E2): how far an entity is from
//! the camera drawing a frame picks whether it is drawn in full, as a cheaper unskinned mesh, or
//! not at all. Presentation-only: chosen per frame, never stored, never hashed. Concepts from
//! Unreal's public Mass representation documentation only (ADR-0067).

use concordia_core::math::Vec3;
pub use concordia_render_types::Representation;

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use concordia_core::id::EntityId;

use crate::kinds::Kinds;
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

/// The cheaper kind `kind`'s representation draws far away, if it has one.
pub(crate) fn cheap_kind(kind: &DrawKind) -> Option<Arc<DrawKind>> {
    let cheap = kind.representation.as_ref()?.instanced.as_ref()?;
    Some(Arc::new(DrawKind {
        mesh: cheap.mesh.clone(),
        material: cheap.material.clone(),
        cast_shadows: cheap.cast_shadows,
        mobility: cheap.mobility,
        ..kind.clone()
    }))
}

/// One frame's choice for a draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Drawn {
    Full,
    Instanced,
    Hidden,
}

/// A world as a camera draws it, kept from frame to frame: a crowd's draws change little, so
/// each frame writes over the last one's.
#[derive(Debug, Default)]
pub(crate) struct KeptWorld {
    world: RenderWorld,
    /// Last frame's kinds' cheaper ones, by the kind's address (each holds its kind, so an address
    /// names one).
    cheap: HashMap<usize, CheapKind>,
}

/// A kind and its cheaper one.
#[derive(Debug)]
struct CheapKind {
    kind: Arc<DrawKind>,
    cheap: Option<Arc<DrawKind>>,
}

impl KeptWorld {
    /// `world` (whose kinds are `kinds`) as a camera at `eye` draws it: itself when it would be
    /// equal. Hand it back with [`KeptWorld::keep`].
    pub(crate) fn draw<'w>(
        &mut self,
        world: &'w RenderWorld,
        kinds: &Kinds,
        eye: Vec3,
    ) -> Cow<'w, RenderWorld> {
        let plain = |d: &DrawItem| d.skin.is_none() && d.represented_by.is_none();
        let same = world.skins.is_empty() && world.instance_clusters.is_empty();
        if same && concordia_core::wide::all(world.draws.len(), |i| plain(&world.draws[i])) {
            *self = Self::default();
            return Cow::Borrowed(world);
        }
        self.write(world, kinds, eye);
        Cow::Owned(std::mem::take(&mut self.world))
    }

    /// Keeps `drawn`, which [`KeptWorld::draw`] gave, for the next frame.
    pub(crate) fn keep(&mut self, drawn: Cow<'_, RenderWorld>) {
        if let Cow::Owned(world) = drawn {
            self.world = world;
        }
    }

    /// Makes the kept world `from` as a camera at `eye` draws it.
    fn write(&mut self, from: &RenderWorld, kinds: &Kinds, eye: Vec3) {
        self.follow_kinds(kinds);
        let cheap = kinds.each(|k| {
            self.cheap
                .get(&std::ptr::from_ref(k).addr())?
                .cheap
                .as_ref()
        });
        // Which draws are drawn, and whether as their cheaper kind.
        let drawn = concordia_core::wide::filter_map(from.draws.len(), |i| {
            match from.drawn_as(&from.draws[i], eye) {
                Drawn::Full => Some((i, None)),
                Drawn::Instanced => Some((i, Some(cheap[i]?))),
                Drawn::Hidden => None,
            }
        });
        let draws = &mut self.world.draws;
        draws.truncate(drawn.len());
        concordia_core::wide::update(draws, |k, to| {
            let (i, cheap) = drawn[k];
            write_draw(to, &from.draws[i], cheap);
        });
        let more = drawn[draws.len()..].iter().map(|&(i, cheap)| {
            let mut draw = from.draws[i].clone();
            write_draw(&mut draw, &from.draws[i], cheap);
            draw
        });
        draws.extend(more);
        self.world = RenderWorld {
            draws: std::mem::take(&mut self.world.draws),
            lights: from.lights.clone(),
            punctual: from.punctual.clone(),
            environment: from.environment.clone(),
            fog: from.fog.clone(),
            height_fog: from.height_fog.clone(),
            cameras: from.cameras.clone(),
            poses: from.poses.clone(),
            skins: Vec::new(),
            pieces: from.pieces.clone(),
            effects: from.effects.clone(),
            decals: from.decals.clone(),
            fog_volumes: from.fog_volumes.clone(),
            time: from.time,
            sprites: from.sprites.clone(),
            instanced: from.instanced.clone(),
            instance_clusters: Vec::new(),
        };
        self.world.build_skins();
    }

    /// Keeps the cheaper kinds of `kinds` only, making those it lacks.
    fn follow_kinds(&mut self, kinds: &Kinds) {
        let mut before = std::mem::take(&mut self.cheap);
        for kind in kinds.shared() {
            let held = before.remove(&Arc::as_ptr(kind).addr());
            let held = held.unwrap_or_else(|| CheapKind {
                kind: kind.clone(),
                cheap: cheap_kind(kind),
            });
            self.cheap.insert(Arc::as_ptr(&held.kind).addr(), held);
        }
    }
}

/// Makes `to` the draw `from`, or its `cheap` representation. Only what changed of its shared
/// parts is counted again: threads doing that for a crowd wait for each other.
fn write_draw(to: &mut DrawItem, from: &DrawItem, cheap: Option<&Arc<DrawKind>>) {
    let kind = cheap.unwrap_or(&from.kind);
    if !Arc::ptr_eq(&to.kind, kind) {
        to.kind = kind.clone();
    }
    let full = cheap.is_none();
    match from.cloth.as_ref().filter(|_| full) {
        Some(cloth) => to.cloth = Some(cloth.clone()),
        None => to.cloth = None,
    }
    to.entity = from.entity;
    to.world = from.world;
    to.skin = from.skin.filter(|_| full);
    to.represented_by = from.represented_by;
    to.instanced = from.instanced || !full;
    to.sim_lod = from.sim_lod;
    to.instance = from.instance;
}

impl RenderWorld {
    /// This world as a camera at `eye` draws it: each draw full, instanced or hidden, and joint
    /// palettes only for draws still skinned.
    pub fn represented(&self, eye: Vec3) -> RenderWorld {
        let mut kept = KeptWorld::default();
        kept.write(self, &Kinds::of(&self.draws), eye);
        kept.world
    }

    /// How `draw` is drawn as seen from `eye` (hidden too when a part its owner's cheap mesh
    /// replaces).
    fn drawn_as(&self, draw: &DrawItem, eye: Vec3) -> Drawn {
        let (Some(by), Some(representation)) = (&draw.represented_by, &draw.representation) else {
            return Drawn::Full;
        };
        let distance = self.position_of(*by, draw).distance(eye);
        match choose(representation, distance) {
            Drawn::Instanced if *by != draw.entity => Drawn::Hidden,
            drawn => drawn,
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
        let draws = &self.draws;
        let needed = concordia_core::wide::filter_map(draws.len(), |i| draws[i].skin);
        let needed: BTreeSet<EntityId> = needed.into_iter().collect();
        let poses = &self.poses;
        let posed = concordia_core::wide::filter_map(poses.len(), |i| {
            let pose = Some(&poses[i]).filter(|p| needed.contains(&p.entity))?;
            SkinView::of(pose)
        });
        self.skins = posed
            .into_iter()
            .chain(
                self.pieces
                    .iter()
                    .filter(|p| needed.contains(&p.entity))
                    .cloned(),
            )
            .collect();
        self.skins.sort_by_key(|s| s.entity);
        let skins = &self.skins;
        concordia_core::wide::update(&mut self.draws, |_, draw| {
            if let Some(owner) = draw.skin
                && skins.binary_search_by_key(&owner, |s| s.entity).is_err()
            {
                draw.skin = None;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use concordia_core::id::{DeterministicIdGen, IdSource};
    use concordia_core::math::Mat4;

    fn kind(mesh: &str, far: Option<f32>) -> Arc<DrawKind> {
        let cheap = || concordia_assets::MeshRenderer {
            mesh: "builtin:mesh/plane".parse().unwrap(),
            material: "builtin:material/default".parse().unwrap(),
            cast_shadows: false,
            mobility: Default::default(),
        };
        Arc::new(DrawKind {
            mesh: mesh.parse().unwrap(),
            material: "builtin:material/default".parse().unwrap(),
            cast_shadows: true,
            mobility: Default::default(),
            representation: far.map(|from| {
                Arc::new(Representation {
                    instanced_from: from,
                    hidden_from: 3.0 * from,
                    instanced: Some(cheap()),
                })
            }),
            params: None,
            receives_decals: true,
            lod_bias: 1.0,
            cull: None,
        })
    }

    /// `n` draws a metre apart, each third one plain, the others cheaper from 5 m and hidden from
    /// 15 m.
    fn row(n: usize) -> RenderWorld {
        let (plain, lod) = (
            kind("builtin:mesh/cube", None),
            kind("builtin:mesh/cube", Some(5.0)),
        );
        let mut ids = DeterministicIdGen::new(1);
        let draws = (0..n).map(|i| {
            let entity = ids.next_id().unwrap();
            let varies = i % 3 > 0;
            DrawItem {
                entity,
                world: Mat4::from_translation(Vec3::X * i as f32),
                kind: if varies { lod.clone() } else { plain.clone() },
                skin: None,
                represented_by: varies.then_some(entity),
                instanced: false,
                sim_lod: Some((i % 4) as u8),
                cloth: None,
                instance: None,
            }
        });
        RenderWorld {
            draws: draws.collect(),
            ..RenderWorld::default()
        }
    }

    #[test]
    fn a_kept_world_is_what_a_fresh_one_would_be() {
        let (mut kept, mut world) = (KeptWorld::default(), row(60));
        for step in 0..8 {
            // The camera walks along the row, a draw moves, one changes kind, some come and go.
            let eye = Vec3::X * (step * 7) as f32;
            world.draws[step].world = Mat4::from_translation(Vec3::Y * step as f32);
            world.draws[step + 20].kind = kind("builtin:mesh/plane", Some(4.0));
            match step % 3 {
                0 => world.draws.truncate(50),
                1 => world.draws = row(70).draws,
                _ => {}
            }
            let drawn = kept.draw(&world, &Kinds::of(&world.draws), eye);
            assert_eq!(*drawn, world.represented(eye), "step {step}");
            let meshes: BTreeSet<_> = drawn.draws.iter().map(|d| d.mesh.to_string()).collect();
            assert_eq!(meshes.len(), 2, "both near and far draws");
            kept.keep(drawn);
        }
    }

    #[test]
    fn a_world_nothing_varies_in_is_drawn_as_it_is() {
        let mut world = row(3);
        world.draws.truncate(1);
        let mut kept = KeptWorld::default();
        let drawn = kept.draw(&world, &Kinds::of(&world.draws), Vec3::ZERO);
        assert!(matches!(drawn, Cow::Borrowed(_)));
    }
}
