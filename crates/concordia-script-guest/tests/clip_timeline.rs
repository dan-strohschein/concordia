//! M21 21.105: a script gives a graph clip node a custom timeline (Godot's
//! `AnimationNodeAnimation` `start_offset`, `timeline_length` and `loop_mode`) as a patch of the
//! entity's `AnimGraphPlayer`, and drops it again.

use concordia_core::id::{DeterministicIdGen, IdSource};
use concordia_script_guest::protocol::edit::merge_patch;
use concordia_script_guest::protocol::{Batch, Command, TickContext};
use concordia_script_guest::{AnimGraphPlayer, ClipTimeline, RunCtx};

/// `player` after the patches `calls` records.
fn patched(player: &AnimGraphPlayer, calls: impl FnOnce(&mut RunCtx<'_>)) -> AnimGraphPlayer {
    let batch = Batch::default();
    let mut sink = |_: &str| {};
    let mut ctx = RunCtx::new(TickContext::default(), &batch, &mut sink);
    calls(&mut ctx);
    let mut json = serde_json::to_value(player).unwrap();
    for command in ctx.finish().commands {
        let Command::Patch {
            component, patch, ..
        } = command
        else {
            panic!("only patches: {command:?}");
        };
        assert_eq!(component, "AnimGraphPlayer");
        merge_patch(&mut json, &serde_json::from_str(&patch).unwrap());
    }
    serde_json::from_value(json).unwrap()
}

fn entity() -> concordia_core::id::EntityId {
    DeterministicIdGen::new(7).next_id().unwrap()
}

#[test]
fn set_clip_timeline_patches_the_graph_player() {
    let player = AnimGraphPlayer::new("builtin:animgraph/hero".parse().unwrap());
    let window = ClipTimeline::new(0.4, 0.6, false).unwrap();
    let set = patched(&player, |ctx| {
        ctx.set_clip_timeline(entity(), "cast_fire", window)
            .unwrap();
    });
    assert_eq!(set.timelines.get("cast_fire"), Some(&window));
    let cleared = patched(&set, |ctx| {
        ctx.clear_clip_timeline(entity(), "cast_fire").unwrap();
    });
    assert!(cleared.timelines.is_empty(), "{:?}", cleared.timelines);
}

#[test]
fn set_clip_timeline_refuses_bad_input() {
    let player = AnimGraphPlayer::new("builtin:animgraph/hero".parse().unwrap());
    patched(&player, |ctx| {
        let bad = ClipTimeline {
            start: 0.0,
            length: -1.0,
            looping: false,
        };
        let err = ctx.set_clip_timeline(entity(), "cast", bad).unwrap_err();
        assert!(err.contains("length"), "{err}");
        let ok = ClipTimeline::new(0.0, 1.0, true).unwrap();
        let err = ctx.set_clip_timeline(entity(), "", ok).unwrap_err();
        assert!(err.contains("node name"), "{err}");
    });
}
