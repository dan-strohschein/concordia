//! Clip lengths (M21 21.68, ADR-0503): each `ClipLibrary` gets the length of every clip the play
//! world loaded for its skin, so a script reads it by name (Godot's
//! `get_animation(name).length`; Unreal's `UAnimSequenceBase::GetPlayLength`). `anim.clip_lengths` fills
//! them in `PrePhysics`, for libraries there at play start and those spawned later.

use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_assets::{AssetRef, Skinned};
use concordia_script_protocol::anim::ClipLibrary;
use concordia_terra::{Phase, Schedule, SystemCtx, View, Without, processor};

use crate::library::{AnimLibrary, unskinned};

/// `anim.clip_lengths`: fills the lengths of libraries that have none.
pub const CLIP_LENGTHS: &str = "anim.clip_lengths";

/// `lib` with the lengths of its clips bound to `skin`, or `None` when it has them or the
/// library loaded none of its clips.
fn with_lengths(library: &AnimLibrary, lib: &ClipLibrary, skin: &AssetRef) -> Option<ClipLibrary> {
    if !lib.lengths.is_empty() {
        return None;
    }
    let lengths: BTreeMap<String, f32> = lib
        .clips
        .iter()
        .filter_map(|(name, clip)| Some((name.clone(), library.clip(clip, skin)?.duration())))
        .collect();
    (!lengths.is_empty()).then(|| ClipLibrary {
        lengths,
        ..lib.clone()
    })
}

/// Adds `anim.clip_lengths` to `PrePhysics`: a library reads its lengths from the tick after it
/// appears (the first tick for one there at play start).
pub fn add_clip_lengths(schedule: &mut Schedule, library: Arc<AnimLibrary>) {
    schedule.add_processor(
        processor(CLIP_LENGTHS, Phase::PrePhysics)
            .reads::<ClipLibrary>()
            .reads::<Skinned>()
            .run(move |view: &mut View<'_>, _: &SystemCtx<'_>| fill(&library, view)),
    );
}

/// Queues the lengths of every library in the view that needs them.
fn fill(library: &AnimLibrary, view: &mut View<'_>) {
    let mut out = Vec::new();
    if let Ok(query) = view.query::<(&ClipLibrary, &Skinned)>() {
        query.for_each(|id, (lib, s)| {
            out.extend(with_lengths(library, lib, &s.skin).map(|l| (id, l)));
        });
    }
    let none = unskinned();
    if let Ok(query) = view.query_filtered::<&ClipLibrary, Without<Skinned>>() {
        query.for_each(|id, lib| {
            out.extend(with_lengths(library, lib, &none).map(|l| (id, l)));
        });
    }
    if let Ok(commands) = view.commands() {
        for (id, lib) in out {
            commands.insert(id, lib);
        }
    }
}
