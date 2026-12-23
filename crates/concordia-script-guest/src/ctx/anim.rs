//! Animation from scripts (M21 21.39, ADR-0454), the Unreal way: clip players (Godot's
//! `AnimationPlayer.play`/`queue`/`seek`/`stop`), graph variables and state machine travel (an
//! AnimInstance's variables; Godot's `AnimationTree.set("parameters/…")` and
//! `AnimationNodeStateMachinePlayback.travel`/`start`), montages (`Montage_Play`, `Montage_Stop`,
//! `Montage_IsPlaying`, `Montage_GetPosition`) and bone attachments (`AttachToComponent` with a
//! socket, Godot's `BoneAttachment3D`). Every call is a command on the engine's own components,
//! applied at the end of the phase, so `anim.sample` sees it the same tick. Reads come from the
//! components themselves: declare `looks_up::<AnimPlayer>()` (or `AnimMontage`, `ClipLibrary`,
//! `AnimGraphPlayer`) and use `find_component`; `AnimFinished`, `MontageEnded` and `AnimEvent`
//! arrive as signals.

use concordia_core::id::EntityId;
use concordia_script_protocol::Target;
use concordia_script_protocol::anim::{
    AnimGraphPlayer, AnimMontage, AnimPlayer, BoneAttachment, ClipLibrary, ClipTimeline,
    QueuedClip, check_blend,
};
use concordia_script_protocol::reference::AssetRef;
use serde_json::json;

use super::RunCtx;

impl RunCtx<'_> {
    /// Plays `clip` from its start on `entity` at speed 1 (Godot's `AnimationPlayer.play`):
    /// starts a clip player, replacing the entity's own.
    pub fn play_clip(
        &mut self,
        entity: impl Into<Target>,
        clip: AssetRef,
        looping: bool,
    ) -> Result<(), String> {
        let player = match looping {
            true => AnimPlayer::new(clip),
            false => AnimPlayer::once(clip),
        };
        self.insert(entity, &player)
    }

    /// Plays `clips` one after another (Godot's `play` then `queue`): each `(clip, looping)`; a
    /// looping clip plays until something else is played.
    pub fn play_clips(
        &mut self,
        entity: impl Into<Target>,
        clips: &[(AssetRef, bool)],
    ) -> Result<(), String> {
        let Some(((first, looping), rest)) = clips.split_first() else {
            return Err("play_clips needs at least one clip".into());
        };
        let mut player = AnimPlayer::new(first.clone());
        player.looping = *looping;
        player.queue = rest
            .iter()
            .map(|(clip, looping)| QueuedClip {
                clip: clip.clone(),
                looping: *looping,
            })
            .collect();
        self.insert(entity, &player)
    }

    /// Plays the clip `entity`'s [`ClipLibrary`] names `name` (Godot's `play("attack")`; declare
    /// `looks_up::<ClipLibrary>()`).
    pub fn play_named(
        &mut self,
        entity: EntityId,
        name: &str,
        looping: bool,
    ) -> Result<(), String> {
        let clip = self.named_clip(entity, name)?;
        self.play_clip(entity, clip, looping)
    }

    /// The clip `entity`'s [`ClipLibrary`] names `name` (declare `looks_up::<ClipLibrary>()`).
    pub fn named_clip(&self, entity: EntityId, name: &str) -> Result<AssetRef, String> {
        let library = self.clip_library(entity)?;
        library
            .get(name)
            .cloned()
            .ok_or_else(|| format!("entity {entity}'s clip library has no clip {name:?}"))
    }

    /// The length in seconds of the clip `entity`'s [`ClipLibrary`] names `name` (Godot's
    /// `get_animation(name).length`; Unreal's `GetPlayLength`), or `None` for a clip it doesn't
    /// name or play hasn't loaded (declare `looks_up::<ClipLibrary>()`).
    pub fn clip_length(&self, entity: EntityId, name: &str) -> Result<Option<f32>, String> {
        let library = self.clip_library(entity)?;
        Ok(library.length(name))
    }

    /// `entity`'s [`ClipLibrary`]; an error when it has none.
    fn clip_library(&self, entity: EntityId) -> Result<ClipLibrary, String> {
        self.find_component::<ClipLibrary>(entity)?
            .ok_or_else(|| format!("entity {entity} has no ClipLibrary"))
    }

    /// Stops `entity`'s clip player, holding its pose (Godot's `stop(keep_state)`).
    pub fn stop_clip(&mut self, entity: impl Into<Target>) {
        self.remove::<AnimPlayer>(entity);
    }

    /// Moves `entity`'s clip player to `seconds` (Godot's `seek`).
    pub fn seek_clip(&mut self, entity: impl Into<Target>, seconds: f32) -> Result<(), String> {
        finite("a seek", seconds)?;
        self.patch(entity, "AnimPlayer", &json!({ "time": seconds }))
    }

    /// Sets `entity`'s clip player's rate (Godot's `speed_scale`; negative plays backward).
    pub fn set_clip_speed(&mut self, entity: impl Into<Target>, speed: f32) -> Result<(), String> {
        finite("a clip speed", speed)?;
        self.patch(entity, "AnimPlayer", &json!({ "speed": speed }))
    }

    /// Sets float graph variable `name` (Godot's `AnimationTree.set("parameters/<name>", v)` for
    /// blend positions and amounts; an AnimInstance float).
    pub fn set_anim_float(
        &mut self,
        entity: impl Into<Target>,
        name: &str,
        value: f32,
    ) -> Result<(), String> {
        finite("a graph float", value)?;
        self.graph_patch(entity, json!({ "floats": { name: value } }))
    }

    /// Sets int graph variable `name`.
    pub fn set_anim_int(
        &mut self,
        entity: impl Into<Target>,
        name: &str,
        value: i32,
    ) -> Result<(), String> {
        self.graph_patch(entity, json!({ "ints": { name: value } }))
    }

    /// Sets bool graph variable `name` (a transition's condition).
    pub fn set_anim_bool(
        &mut self,
        entity: impl Into<Target>,
        name: &str,
        value: bool,
    ) -> Result<(), String> {
        self.graph_patch(entity, json!({ "bools": { name: value } }))
    }

    /// Bool graph variable `name` of `entity`'s graph player as of the run (Godot's
    /// `AnimationTree.get("parameters/<name>")`); a one-shot's live state is `<node>-active`
    /// (`Montage_IsActive`). `None` without a player or the variable; declare
    /// `looks_up::<AnimGraphPlayer>()`.
    pub fn anim_bool(&self, entity: EntityId, name: &str) -> Result<Option<bool>, String> {
        let player = self.find_component::<AnimGraphPlayer>(entity)?;
        Ok(player.and_then(|p| p.bools.get(name).copied()))
    }

    /// Fires `triggers` for the graph's next evaluation (one call per entity and run: a later
    /// call in the same run replaces the list).
    pub fn fire_anim_triggers(
        &mut self,
        entity: impl Into<Target>,
        triggers: &[&str],
    ) -> Result<(), String> {
        self.graph_patch(entity, json!({ "triggers": triggers }))
    }

    /// Travels state machine `machine` to `state` along its transitions (Godot's
    /// `playback.travel`; a state it can't reach is entered at once).
    pub fn travel_state(
        &mut self,
        entity: impl Into<Target>,
        machine: &str,
        state: &str,
    ) -> Result<(), String> {
        self.graph_patch(entity, json!({ "travel": { machine: state } }))
    }

    /// Enters `state` of state machine `machine` at once from its start (Godot's
    /// `playback.start`).
    pub fn start_state(
        &mut self,
        entity: impl Into<Target>,
        machine: &str,
        state: &str,
    ) -> Result<(), String> {
        self.graph_patch(entity, json!({ "start": { machine: state } }))
    }

    /// Gives graph clip node `node` a custom timeline (Godot's `AnimationNodeAnimation` with
    /// `use_custom_timeline` on and `stretch_time_scale` off: `start_offset`, `timeline_length`,
    /// `loop_mode`; Unreal's sequence player start position and a montage section's length): it
    /// plays only that window of its clip, from the window's start on each restart.
    pub fn set_clip_timeline(
        &mut self,
        entity: impl Into<Target>,
        node: &str,
        timeline: ClipTimeline,
    ) -> Result<(), String> {
        timeline.check()?;
        node_name(node)?;
        self.graph_patch(entity, json!({ "timelines": { node: timeline } }))
    }

    /// Drops graph clip node `node`'s custom timeline: it plays its whole clip again.
    pub fn clear_clip_timeline(
        &mut self,
        entity: impl Into<Target>,
        node: &str,
    ) -> Result<(), String> {
        node_name(node)?;
        self.graph_patch(entity, json!({ "timelines": { node: null } }))
    }

    /// Plays `montage` over `entity`'s pose (`Montage_Play`), replacing a montage it plays.
    pub fn montage_play(
        &mut self,
        entity: impl Into<Target>,
        montage: &AnimMontage,
    ) -> Result<(), String> {
        montage.check()?;
        self.insert(entity, montage)
    }

    /// Blends `entity`'s montage out over `blend_out` seconds (`Montage_Stop`); it then ends as
    /// interrupted.
    pub fn montage_stop(
        &mut self,
        entity: impl Into<Target>,
        blend_out: f32,
    ) -> Result<(), String> {
        check_blend("stop", blend_out)?;
        self.patch(entity, "AnimMontage", &json!({ "stop": blend_out }))
    }

    /// `entity`'s montage as of the run, if it plays one (`Montage_IsPlaying`; its `time` is
    /// `Montage_GetPosition`; declare `looks_up::<AnimMontage>()`).
    pub fn montage(&self, entity: EntityId) -> Result<Option<AnimMontage>, String> {
        self.find_component::<AnimMontage>(entity)
    }

    /// Attaches `entity` to a bone of `character`, which becomes its parent (`AttachToComponent`
    /// with a socket name; Godot's `BoneAttachment3D`): it follows the bone every tick.
    pub fn attach_to_bone(
        &mut self,
        entity: impl Into<Target>,
        character: impl Into<Target>,
        attachment: &BoneAttachment,
    ) -> Result<(), String> {
        attachment.check()?;
        let entity = entity.into();
        self.insert(entity, attachment)?;
        self.set_parent(entity, character);
        Ok(())
    }

    /// Stops `entity` following a bone (`DetachFromComponent` keeping its parent).
    pub fn detach_from_bone(&mut self, entity: impl Into<Target>) {
        self.remove::<BoneAttachment>(entity);
    }

    fn graph_patch(
        &mut self,
        entity: impl Into<Target>,
        patch: serde_json::Value,
    ) -> Result<(), String> {
        self.patch(entity, "AnimGraphPlayer", &patch)
    }
}

/// Refuses an empty graph node name.
fn node_name(node: &str) -> Result<(), String> {
    match node.is_empty() {
        true => Err("a graph node name must not be empty".into()),
        false => Ok(()),
    }
}

/// Refuses a value that isn't finite.
fn finite(what: &str, value: f32) -> Result<(), String> {
    match value.is_finite() {
        true => Ok(()),
        false => Err(format!("{what} must be finite, got {value}")),
    }
}
