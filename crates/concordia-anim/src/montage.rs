//! Montages (M21 21.39, ADR-0454): `anim.montage` plays each entity's `AnimMontage` clip over the
//! pose `anim.sample` just wrote, blended in, out at its end and out on a stop (Unreal's
//! `Montage_Play`, `Montage_Stop`, `Montage_IsPlaying`, `Montage_GetPosition`; Godot's one-shot
//! over a tree). A montage that has blended out is removed and raises `MontageEnded`. LOD-aware
//! like `anim.sample`, and per entity, so it is the same at any thread count.

use std::sync::Arc;

use concordia_assets::{AssetRef, Skinned};
use concordia_core::id::EntityId;
use concordia_terra::{CommandBuffer, Phase, Schedule, SystemCtx, View, processor};

pub use concordia_script_protocol::anim::AnimMontage;

use crate::attach::ATTACH;
use crate::events::{AnimEvent, MontageEnded, crossed_events};
use crate::graph_player::AnimGraphPlayer;
use crate::library::AnimLibrary;
use crate::player::AnimPlayer;
use crate::player::{advance, reaches_end};
use crate::pose::Pose;
use crate::processors::{CHUNK, SAMPLE, ids_with};

/// `anim.montage`: plays montages over the sampled pose, after `anim.sample` and before
/// `anim.attach`.
pub const MONTAGE: &str = "anim.montage";

/// Adds `anim.montage` to `FrameEnd`.
pub(crate) fn add_montages(schedule: &mut Schedule, library: Arc<AnimLibrary>) {
    schedule.add_processor(
        processor(MONTAGE, Phase::FrameEnd)
            .writes::<AnimMontage>()
            .writes::<Pose>()
            .reads::<Skinned>()
            .reads::<AnimPlayer>()
            .reads::<AnimGraphPlayer>()
            .lod()
            .after(SAMPLE)
            .before(ATTACH)
            .run(move |view: &mut View<'_>, ctx: &SystemCtx<'_>| {
                play_all(&library, view, ctx);
            }),
    );
}

/// Advances every due montage and blends it into its entity's pose, in parallel.
fn play_all(library: &AnimLibrary, view: &mut View<'_>, ctx: &SystemCtx<'_>) {
    let mut driven = ids_with::<AnimPlayer>(view);
    driven.extend(ids_with::<AnimGraphPlayer>(view));
    let Ok(query) = view.query::<(&mut AnimMontage, &Skinned, &mut Pose)>() else {
        return;
    };
    query.par_for_each_deferred_due(
        ctx.jobs,
        CHUNK,
        |commands, id, due, (montage, skinned, pose)| {
            if !driven.contains(&id) {
                rest(library, &skinned.skin, pose);
            }
            play_one(library, due.dt, montage, &skinned.skin, pose, commands, id);
        },
    );
}

/// Resets the pose of an entity no player drives, so its montage blends from the rest pose.
fn rest(library: &AnimLibrary, skin: &AssetRef, pose: &mut Pose) {
    if let Some(skeleton) = library.skeleton(skin) {
        skeleton.reset(pose);
    }
}

/// One montage's step: unknown clips hold (and are logged once at play start, like players'); a
/// bad montage is removed as interrupted.
fn play_one(
    library: &AnimLibrary,
    dt: f32,
    montage: &mut AnimMontage,
    skin: &AssetRef,
    pose: &mut Pose,
    commands: &mut CommandBuffer,
    id: EntityId,
) {
    if let Err(reason) = montage.check() {
        tracing::warn!(target: "concordia::anim", entity = %id, reason, "montage removed");
        end(montage, true, commands, id);
        return;
    }
    let (Some(skeleton), Some(clip)) = (library.skeleton(skin), library.clip(&montage.clip, skin))
    else {
        return;
    };
    let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
    let duration = clip.duration();
    let delta = dt * montage.rate;
    let reached = !montage.looping && reaches_end(montage.time, delta, duration);
    let weight_before = montage.weight;
    crossed_events(
        clip.events(),
        duration,
        montage.looping,
        montage.time,
        delta,
    )
    .into_iter()
    .filter_map(|c| clip.events().get(c.event))
    .for_each(|e| {
        commands.signal(
            id,
            AnimEvent {
                name: e.name.clone(),
                clip: montage.clip.clone(),
                node: None,
                time: e.time,
                weight: weight_before,
            },
        )
    });
    montage.time = advance(montage.time, delta, duration, montage.looping);
    montage.elapsed += dt;
    if montage.stop.is_some() {
        montage.stopping += dt;
    }
    montage.weight = montage.blend_weight(duration);
    if montage.weight > 0.0 {
        let mut shot = skeleton.rest_pose();
        let sampled = clip
            .sample(montage.time, &mut shot)
            .and_then(|()| pose.nlerp_toward(&shot, montage.weight, None));
        debug_assert!(
            sampled.is_ok(),
            "the montage clip is bound to this skeleton"
        );
    }
    let stopped = montage.stop.is_some() && montage.weight <= 0.0;
    if reached || stopped {
        end(montage, stopped && !reached, commands, id);
    }
}

/// Removes the montage and raises `MontageEnded`.
fn end(montage: &AnimMontage, interrupted: bool, commands: &mut CommandBuffer, id: EntityId) {
    commands.remove::<AnimMontage>(id);
    commands.signal(
        id,
        MontageEnded {
            clip: montage.clip.clone(),
            slot: montage.slot.clone(),
            interrupted,
        },
    );
}
