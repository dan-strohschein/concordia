//! Timelines (M21 21.30; Unreal's `UTimelineComponent` / `FTimeline`, Godot's `Tween`): tracks on
//! one time axis, played by `anim.tween` after the entity's plain tweens. Each tick first applies
//! the [`TweenControl`] signals delivered to it, then advances every playing timeline of every
//! active entity in id order. A tick's advance is cut into sweeps, one per lap it touches: a
//! sweep writes the property tracks and sends the value tracks it overlaps, evaluated where it
//! ends, then the event keys it crosses (the clip-event crossing rule, a lap's end included).

use concordia_core::id::EntityId;
use concordia_script_protocol::tween::{
    Timeline, TimelinePause, TimelineTrack, Timelines, TweenCallback, TweenControl, TweenFinished,
    TweenOp, TweenStep,
};
use concordia_terra::{InactiveInHierarchy, SimClock, Without, World, is_paused};

use crate::events::crossed_times;
use crate::property::field::FieldCodecs;
use crate::tween::{ease, write_tween};

/// Most laps one tick may play (a guard against tiny looping timelines).
const MAX_LAPS_PER_TICK: u32 = 1024;

/// Applies this tick's controls, then advances every active entity's timelines by `dt` scaled
/// seconds (unscaled for timelines that ignore time dilation).
pub(crate) fn tick_timelines(codecs: &FieldCodecs, world: &mut World, dt: f32) {
    apply_controls(codecs, world);
    let unscaled = world
        .resource::<SimClock>()
        .map_or(dt, |c| 1.0 / c.rate.hz() as f32);
    let mut ids = Vec::new();
    if let Ok(mut query) = world.query_filtered::<&Timelines, Without<InactiveInHierarchy>>() {
        query.for_each(world, |id, t| {
            if t.timelines.iter().any(|t| t.playing) {
                ids.push(id);
            }
        });
    }
    if ids.is_empty() {
        return;
    }
    ids.sort_unstable();
    let asleep = concordia_scene::builtin::asleep(world);
    let paused = is_paused(world);
    for id in ids {
        let Some(Timelines { timelines }) = world.get::<Timelines>(id).cloned() else {
            continue;
        };
        let asleep = asleep.binary_search(&id).is_ok();
        let mut kept = Vec::with_capacity(timelines.len());
        for mut timeline in timelines {
            let runs = timeline.playing
                && match timeline.pause {
                    TimelinePause::Bound => !asleep,
                    TimelinePause::Stop => !paused,
                    TimelinePause::Process => true,
                };
            let step = if timeline.ignore_time_dilation {
                unscaled
            } else {
                dt
            };
            let finished = runs && Player::new(codecs, world, id).play(&mut timeline, step);
            if finished {
                world.signal(
                    id,
                    TweenFinished {
                        timeline: timeline.id,
                    },
                );
            }
            if !finished || timeline.keep_when_finished {
                kept.push(timeline);
            }
        }
        store(world, id, kept);
    }
}

/// Writes an entity's timelines back (the component stays when empty).
fn store(world: &mut World, id: EntityId, timelines: Vec<Timeline>) {
    let written = world.insert(id, Timelines { timelines });
    debug_assert!(written.is_ok(), "the entity was just queried");
}

/// Applies the delivered [`TweenControl`]s in delivery order.
fn apply_controls(codecs: &FieldCodecs, world: &mut World) {
    let controls = world.signals::<TweenControl>().to_vec();
    for (id, control) in controls {
        if !world.contains(id) {
            continue;
        }
        let mut timelines = world.get::<Timelines>(id).cloned().unwrap_or_default();
        let found = timelines
            .timelines
            .iter()
            .position(|t| t.id == control.timeline);
        match (control.op, found) {
            (TweenOp::Start(timeline), found) => {
                let checked = timeline.check().and_then(|()| match timeline.id {
                    t if t == control.timeline => Ok(()),
                    _ => Err("the started timeline's id differs from the control's".into()),
                });
                if let Err(reason) = checked {
                    warn(id, control.timeline, &reason);
                    continue;
                }
                match found {
                    Some(i) => timelines.timelines[i] = timeline,
                    None => timelines.timelines.push(timeline),
                }
            }
            (_, None) => continue,
            (TweenOp::Kill, Some(i)) => {
                timelines.timelines.remove(i);
            }
            (TweenOp::Seek(time), Some(i)) => {
                let timeline = &mut timelines.timelines[i];
                if time.is_finite() {
                    timeline.position = time.clamp(0.0, timeline.length);
                    Player::new(codecs, world, id).seek(timeline);
                } else {
                    warn(id, control.timeline, "a seek must be finite");
                }
            }
            (op, Some(i)) => control_one(&mut timelines.timelines[i], op, id),
        }
        store(world, id, timelines.timelines);
    }
}

/// Play, reverse, pause, stop and play-rate changes of one timeline.
fn control_one(timeline: &mut Timeline, op: TweenOp, id: EntityId) {
    match op {
        TweenOp::Play => (timeline.playing, timeline.reverse) = (true, false),
        TweenOp::Reverse => (timeline.playing, timeline.reverse) = (true, true),
        TweenOp::Pause => timeline.playing = false,
        TweenOp::Stop => {
            (timeline.playing, timeline.reverse) = (false, false);
            (timeline.position, timeline.laps) = (0.0, 0);
            new_lap(timeline);
        }
        TweenOp::SetPlayRate(rate) if rate.is_finite() && rate > 0.0 => timeline.play_rate = rate,
        TweenOp::SetPlayRate(_) => warn(id, timeline.id, "a play rate must be finite and above 0"),
        TweenOp::Start(_) | TweenOp::Kill | TweenOp::Seek(_) => {}
    }
}

fn warn(id: EntityId, timeline: u64, reason: &str) {
    tracing::warn!(target: "concordia::anim", entity = %id, timeline, reason, "tween control ignored");
}

/// Forgets the start values property tracks capture each lap.
fn new_lap(timeline: &mut Timeline) {
    for track in &mut timeline.tracks {
        if let TimelineTrack::Property(p) = track
            && !p.keep_from
        {
            p.tween.from = None;
        }
    }
}

/// Plays one entity's timelines into the world.
struct Player<'a> {
    codecs: &'a FieldCodecs,
    world: &'a mut World,
    owner: EntityId,
}

/// One stretch of a lap a tick covers: from `a` to `b`, `reached` when it hits the lap's end.
#[derive(Debug, Clone, Copy)]
struct Sweep {
    a: f32,
    b: f32,
    reached: bool,
    reverse: bool,
}

impl<'a> Player<'a> {
    fn new(codecs: &'a FieldCodecs, world: &'a mut World, owner: EntityId) -> Self {
        Self {
            codecs,
            world,
            owner,
        }
    }

    /// Advances `timeline` by `dt` seconds times its play rate; true once its last lap ends.
    fn play(&mut self, timeline: &mut Timeline, dt: f32) -> bool {
        let mut remaining = (dt * timeline.play_rate).max(0.0);
        for _ in 0..MAX_LAPS_PER_TICK {
            let reverse = timeline.reverse;
            let a = timeline.position.clamp(0.0, timeline.length);
            let room = if reverse { a } else { timeline.length - a };
            let step = remaining.min(room);
            let reached = remaining >= room;
            let b = if reverse { a - step } else { a + step };
            self.sweep(
                timeline,
                Sweep {
                    a,
                    b,
                    reached,
                    reverse,
                },
            );
            (timeline.position, remaining) = (b, remaining - step);
            if !reached {
                return false;
            }
            timeline.laps = timeline.laps.saturating_add(1);
            if timeline.loops != 0 && timeline.laps >= timeline.loops {
                (timeline.playing, timeline.laps) = (false, 0);
                return true;
            }
            timeline.position = if reverse { timeline.length } else { 0.0 };
            new_lap(timeline);
            // A lap that took no time (a zero-length timeline) plays once per tick.
            if remaining <= 0.0 || step <= 0.0 {
                return false;
            }
        }
        false
    }

    /// Writes the property and value tracks at the timeline's position (no events).
    fn seek(&mut self, timeline: &mut Timeline) {
        let at = timeline.position;
        let mut broken = Vec::new();
        for (i, track) in timeline.tracks.iter_mut().enumerate() {
            if track.span().0 <= at && !matches!(track, TimelineTrack::Event(_)) {
                self.write(timeline.id, track, at, i, &mut broken);
            }
        }
        drop_broken(timeline, &broken);
    }

    /// Writes and sends the tracks `sweep` overlaps, then the events it crosses.
    fn sweep(&mut self, timeline: &mut Timeline, sweep: Sweep) {
        let mut broken = Vec::new();
        for (i, track) in timeline.tracks.iter_mut().enumerate() {
            let (start, duration) = track.span();
            if !matches!(track, TimelineTrack::Event(_)) && overlaps(start, duration, sweep) {
                self.write(timeline.id, track, sweep.b, i, &mut broken);
            }
        }
        self.fire(timeline, sweep);
        drop_broken(timeline, &broken);
    }

    /// Evaluates one property or value track at `time`; a broken property track is listed.
    fn write(
        &mut self,
        id: u64,
        track: &mut TimelineTrack,
        time: f32,
        index: usize,
        broken: &mut Vec<usize>,
    ) {
        match track {
            TimelineTrack::Property(p) => {
                let target = p.entity.unwrap_or(self.owner);
                p.tween.elapsed = time;
                let written =
                    write_tween(self.codecs, self.world, target, &mut p.tween, p.relative);
                if let Err(reason) = written {
                    tracing::warn!(target: "concordia::anim", entity = %target, timeline = id, component = p.tween.component, field = p.tween.field, reason, "timeline track dropped");
                    broken.push(index);
                }
            }
            TimelineTrack::Value(v) => {
                let x = progress(time - v.start, v.duration);
                let k = ease(v.transition, v.ease, x);
                let value = v.from.iter().zip(&v.to).map(|(a, b)| a + (b - a) * k);
                let step = TweenStep {
                    timeline: id,
                    method: v.method.clone(),
                    value: value.collect(),
                };
                self.world.signal(v.entity.unwrap_or(self.owner), step);
            }
            TimelineTrack::Event(_) => {}
        }
    }

    /// Raises a [`TweenCallback`] for each event key `sweep` crosses, in crossing order.
    fn fire(&mut self, timeline: &Timeline, sweep: Sweep) {
        let events: Vec<_> = timeline
            .tracks
            .iter()
            .filter_map(|t| match t {
                TimelineTrack::Event(e) => Some(e),
                _ => None,
            })
            .collect();
        if events.is_empty() {
            return;
        }
        let order: Vec<usize> = if timeline.length > 0.0 {
            let times: Vec<f32> = events.iter().map(|e| e.time).collect();
            crossed_times(&times, timeline.length, false, sweep.a, sweep.b - sweep.a)
                .into_iter()
                .map(|c| c.event)
                .collect()
        } else if sweep.reached {
            (0..events.len()).collect()
        } else {
            Vec::new()
        };
        for i in order {
            let e = events[i];
            let call = TweenCallback {
                timeline: timeline.id,
                method: e.method.clone(),
                args: e.args.clone(),
            };
            self.world.signal(e.entity.unwrap_or(self.owner), call);
        }
    }
}

/// Removes the tracks at `broken` (ascending indices).
fn drop_broken(timeline: &mut Timeline, broken: &[usize]) {
    for &i in broken.iter().rev() {
        timeline.tracks.remove(i);
    }
}

/// Whether a span starting at `start` and lasting `duration` is touched by `sweep` and wasn't
/// already finished at its beginning (in its direction).
fn overlaps(start: f32, duration: f32, sweep: Sweep) -> bool {
    let end = start + duration;
    let Sweep { a, b, reached, .. } = sweep;
    if sweep.reverse {
        (end > b || (reached && end == b)) && (end <= a || start < a)
    } else {
        (start < b || (reached && start == b)) && (start >= a || end > a)
    }
}

/// How far through a span `into` seconds is, 0..=1 (a zero-length span is done once reached).
fn progress(into: f32, duration: f32) -> f32 {
    match duration > 0.0 {
        true => (into / duration).clamp(0.0, 1.0),
        false if into >= 0.0 => 1.0,
        false => 0.0,
    }
}
