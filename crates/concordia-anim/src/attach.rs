//! `BoneAttachment` (M2 phase 2.4.4, Godot's `BoneAttachment3D`; M21 21.39 adds Unreal's socket
//! offset and an external target): an entity that follows one bone of a posed character; items
//! are children of the attachment entity. The component lives in the script protocol.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use concordia_assets::Skinned;
use concordia_core::id::EntityId;
use concordia_core::math::Mat4;
use concordia_scene::builtin::{Parent, Transform, world_matrix_with};
use concordia_terra::{Phase, Schedule, SystemCtx, View, processor};

pub use concordia_script_protocol::anim::{BoneAttachment, BoneOffset};

use crate::library::AnimLibrary;
use crate::pose::{Pose, matrix_transform};
use crate::processors::SAMPLE;

/// `anim.attach`: moves bone attachments to their bones, after `anim.sample`.
pub const ATTACH: &str = "anim.attach";

/// Adds `anim.attach` to `FrameEnd`, after `anim.sample`.
pub(crate) fn add_attach(schedule: &mut Schedule, library: Arc<AnimLibrary>) {
    let warned = Mutex::new(BTreeSet::new());
    schedule.add_processor(
        processor(ATTACH, Phase::FrameEnd)
            .reads::<BoneAttachment>()
            .reads::<Parent>()
            .reads::<Pose>()
            .reads::<Skinned>()
            .writes::<Transform>()
            .after(SAMPLE)
            .run(move |view: &mut View<'_>, _: &SystemCtx<'_>| {
                attach_all(&library, &warned, view);
            }),
    );
}

/// One attachment: the entity, its parent (if any) and what it follows.
struct Wanted {
    id: EntityId,
    parent: Option<EntityId>,
    attachment: BoneAttachment,
}

/// Places every attachment whose character has a pose and the named bone; others keep their
/// transform and are logged once each.
fn attach_all(library: &AnimLibrary, warned: &Mutex<BTreeSet<EntityId>>, view: &mut View<'_>) {
    let wanted = attachments(view);
    let characters: Vec<EntityId> = wanted.keys().copied().collect();
    let mut bones: BTreeMap<EntityId, Mat4> = BTreeMap::new();
    if let Ok(query) = view.query::<(&Pose, &Skinned)>() {
        query.for_each_of(&characters, |character, (pose, skinned)| {
            let Some(skeleton) = library.skeleton(&skinned.skin) else {
                return;
            };
            for w in &wanted[&character] {
                let matrix = skeleton
                    .index_of(&w.attachment.bone)
                    .and_then(|j| skeleton.entity_matrix(pose, j));
                if let Some(m) = matrix {
                    bones.insert(w.id, m * offset_matrix(&w.attachment.offset));
                }
            }
        });
    }
    let into_parent = parent_spaces(view, &wanted);
    let mut placed: BTreeMap<EntityId, Transform> = BTreeMap::new();
    for (character, list) in &wanted {
        for w in list {
            let Some(bone) = bones.get(&w.id) else {
                continue;
            };
            let space = match w.parent == Some(*character) {
                true => Some(Mat4::IDENTITY),
                false => into_parent.get(&(w.id, *character)).copied(),
            };
            if let Some(space) = space {
                placed.insert(w.id, matrix_transform(space * *bone));
            }
        }
    }
    let ids: Vec<EntityId> = placed.keys().copied().collect();
    if let Ok(query) = view.query::<&mut Transform>() {
        query.for_each_of(&ids, |id, t| *t = placed[&id]);
    }
    warn_unplaced(&wanted, &placed, warned);
}

/// The offset as a matrix (identity when it isn't valid).
fn offset_matrix(offset: &BoneOffset) -> Mat4 {
    match offset.is_valid() {
        true => Mat4::from_scale_rotation_translation(
            offset.scale,
            offset.rotation.normalize(),
            offset.translation,
        ),
        false => Mat4::IDENTITY,
    }
}

/// Attachments grouped by the character they follow (sorted): the `target`, else the parent.
fn attachments(view: &mut View<'_>) -> BTreeMap<EntityId, Vec<Wanted>> {
    let mut by_character: BTreeMap<EntityId, Vec<Wanted>> = BTreeMap::new();
    let mut parents: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    if let Ok(query) = view.query::<(&BoneAttachment, &Parent)>() {
        query.for_each(|id, (_, p)| {
            parents.insert(id, p.0);
        });
    }
    if let Ok(query) = view.query::<&BoneAttachment>() {
        query.for_each(|id, a| {
            let parent = parents.get(&id).copied();
            if let Some(character) = a.target.or(parent) {
                by_character.entry(character).or_default().push(Wanted {
                    id,
                    parent,
                    attachment: a.clone(),
                });
            }
        });
    }
    by_character
}

/// For each attachment that follows a character other than its parent: the matrix from that
/// character's space into the attachment's parent's space (the world, without a parent).
fn parent_spaces(
    view: &mut View<'_>,
    wanted: &BTreeMap<EntityId, Vec<Wanted>>,
) -> BTreeMap<(EntityId, EntityId), Mat4> {
    let targeted: Vec<(EntityId, Option<EntityId>, EntityId)> = wanted
        .iter()
        .flat_map(|(c, list)| list.iter().map(move |w| (w.id, w.parent, *c)))
        .filter(|(_, parent, c)| *parent != Some(*c))
        .collect();
    if targeted.is_empty() {
        return BTreeMap::new();
    }
    let mut transforms: BTreeMap<EntityId, Transform> = BTreeMap::new();
    if let Ok(query) = view.query::<&Transform>() {
        query.for_each(|id, t| {
            transforms.insert(id, *t);
        });
    }
    let mut links: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    if let Ok(query) = view.query::<&Parent>() {
        query.for_each(|id, p| {
            links.insert(id, p.0);
        });
    }
    let world = |e: EntityId| {
        world_matrix_with(e, &|x| transforms.get(&x).copied(), &|x| {
            links.get(&x).copied()
        })
    };
    targeted
        .into_iter()
        .filter_map(|(id, parent, character)| {
            let to_world = world(character)?;
            let from_world = match parent {
                Some(p) => world(p)?.inverse(),
                None => Mat4::IDENTITY,
            };
            Some(((id, character), from_world * to_world))
        })
        .collect()
}

/// Logs each attachment that couldn't be placed (no such bone, or a character without a pose),
/// once.
fn warn_unplaced(
    wanted: &BTreeMap<EntityId, Vec<Wanted>>,
    placed: &BTreeMap<EntityId, Transform>,
    warned: &Mutex<BTreeSet<EntityId>>,
) {
    let Ok(mut warned) = warned.lock() else {
        return;
    };
    for (character, list) in wanted {
        for w in list.iter().filter(|w| !placed.contains_key(&w.id)) {
            if warned.insert(w.id) {
                tracing::warn!(target: "concordia::anim", entity = %w.id, %character, bone = w.attachment.bone, "bone attachment not placed: its character has no pose, or no such bone");
            }
        }
    }
}
