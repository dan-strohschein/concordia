//! Tweens and timelines (M2 2.4.4; M21 21.30): the data `concordia-anim`'s `anim.tween` system
//! plays, shared with the guest SDK so scripts build them. A [`Timeline`] is Unreal's
//! `UTimelineComponent` (property, value and event tracks on one time axis; play, reverse, stop,
//! seek, play rate, looping, `SetIgnoreTimeDilation`); [`TweenBuilder`] lays Godot's `Tween`
//! steps (`chain`, `parallel`, `set_delay`, `tween_interval`) out on that axis. Scripts start and
//! drive timelines with the [`TweenControl`] signal; the engine answers with [`TweenStep`],
//! [`TweenCallback`] and [`TweenFinished`].

use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// A tween curve's shape (Godot's `Tween.TransitionType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum Transition {
    /// Constant speed.
    #[default]
    Linear,
    /// A quarter sine wave.
    Sine,
    /// t⁵.
    Quint,
    /// t⁴.
    Quart,
    /// t².
    Quad,
    /// 2^(10(t − 1)).
    Expo,
    /// A spring that overshoots and settles.
    Elastic,
    /// t³.
    Cubic,
    /// A quarter circle.
    Circ,
    /// Bounces at the end.
    Bounce,
    /// Pulls back before going.
    Back,
    /// Godot's damped spring.
    Spring,
}

/// Which end of the curve the shape applies to (Godot's `Tween.EaseType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum Ease {
    /// Slow start.
    In,
    /// Slow end.
    Out,
    /// Slow at both ends.
    #[default]
    InOut,
    /// Fast at both ends.
    OutIn,
}

/// One field eased from its value toward `to`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct PropertyTween {
    /// The component's name, e.g. "Transform".
    pub component: String,
    /// JSON pointer to a number or an array of numbers in it, e.g. "/translation".
    pub field: String,
    /// Target value (one number per element).
    pub to: Vec<f32>,
    /// Start value; captured from the field when the delay ends, unless given.
    #[serde(default)]
    pub from: Option<Vec<f32>>,
    /// Seconds from start to target (0 jumps).
    #[reflect(range(min = 0.0, max = 1000000.0))]
    pub duration: f32,
    /// Seconds to wait before starting.
    #[serde(default)]
    #[reflect(range(min = 0.0, max = 1000000.0))]
    pub delay: f32,
    /// Seconds since the tween was added (delay included).
    #[serde(default)]
    pub elapsed: f32,
    /// The curve's shape (default linear).
    #[serde(default)]
    pub transition: Transition,
    /// Which end the shape applies to (default in-out).
    #[serde(default)]
    pub ease: Ease,
}

impl PropertyTween {
    /// A linear, in-out tween of `component`'s `field` to `to` over `duration` seconds.
    pub fn new(component: &str, field: &str, to: Vec<f32>, duration: f32) -> Self {
        Self {
            component: component.to_owned(),
            field: field.to_owned(),
            to,
            from: None,
            duration,
            delay: 0.0,
            elapsed: 0.0,
            transition: Transition::default(),
            ease: Ease::default(),
        }
    }
}

/// The timelines an entity owns (Unreal's `UTimelineComponent`s; Godot's tweens bound to the
/// node). A timeline dies with its entity; the component stays when it empties, so scripts can
/// keep reading it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Animation", default)]
#[serde(deny_unknown_fields)]
pub struct Timelines {
    /// Live timelines, in start order.
    pub timelines: Vec<Timeline>,
}

impl Timelines {
    /// The timeline with handle `id`.
    pub fn get(&self, id: u64) -> Option<&Timeline> {
        self.timelines.iter().find(|t| t.id == id)
    }

    /// Whether timeline `id` exists (Godot's `Tween.is_valid`).
    pub fn is_valid(&self, id: u64) -> bool {
        self.get(id).is_some()
    }

    /// Whether timeline `id` exists and plays (Godot's `Tween.is_running`, Unreal's `IsPlaying`).
    pub fn is_running(&self, id: u64) -> bool {
        self.get(id).is_some_and(|t| t.playing)
    }
}

/// When a timeline advances while the game is paused (Godot's `Tween.TweenPauseMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum TimelinePause {
    /// As its entity ticks (its pause tags).
    #[default]
    Bound,
    /// Not while the game is paused.
    Stop,
    /// Always, paused or not (Unreal's `bTickEvenWhenPaused`).
    Process,
}

/// Tracks on one time axis, played forward or back (Unreal's `FTimeline`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(default)]
#[serde(default, deny_unknown_fields)]
pub struct Timeline {
    /// The handle scripts control it by (unique on its entity; never 0).
    pub id: u64,
    /// The tracks, written in order each tick.
    pub tracks: Vec<TimelineTrack>,
    /// Seconds in one lap (Unreal's `TimelineLength`).
    #[reflect(range(min = 0.0, max = 1000000.0))]
    pub length: f32,
    /// Seconds into the current lap.
    pub position: f32,
    /// Speed multiplier (Unreal's `SetPlayRate`, Godot's `set_speed_scale`); above 0.
    pub play_rate: f32,
    /// Whether it advances.
    pub playing: bool,
    /// Whether it plays backward (Unreal's `Reverse`).
    pub reverse: bool,
    /// Laps to play; 0 loops forever (Godot's `set_loops`).
    pub loops: u32,
    /// Laps completed.
    pub laps: u32,
    /// Advance in unscaled time (Unreal's `SetIgnoreTimeDilation`, Godot's `set_ignore_time_scale`).
    pub ignore_time_dilation: bool,
    /// When it advances while the game is paused.
    pub pause: TimelinePause,
    /// Kept, stopped at its end, when it finishes (Unreal's way); otherwise removed (Godot's).
    pub keep_when_finished: bool,
}

impl Default for Timeline {
    fn default() -> Self {
        Self {
            id: 0,
            tracks: Vec::new(),
            length: 0.0,
            position: 0.0,
            play_rate: 1.0,
            playing: true,
            reverse: false,
            loops: 1,
            laps: 0,
            ignore_time_dilation: false,
            pause: TimelinePause::Bound,
            keep_when_finished: false,
        }
    }
}

impl Timeline {
    /// Checks the timing and every track; the error names the first bad field.
    pub fn check(&self) -> Result<(), String> {
        if self.id == 0 {
            return Err("timeline id must not be 0".into());
        }
        seconds("timeline length", self.length)?;
        seconds("timeline position", self.position)?;
        if !(self.play_rate.is_finite() && self.play_rate > 0.0) {
            return Err(format!(
                "play rate must be finite and above 0, not {}",
                self.play_rate
            ));
        }
        for (i, track) in self.tracks.iter().enumerate() {
            track.check().map_err(|e| format!("track {i}: {e}"))?;
        }
        Ok(())
    }
}

/// One track of a [`Timeline`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum TimelineTrack {
    /// A component field eased over a span (Godot's `PropertyTweener`).
    Property(TimelineProperty),
    /// A value eased over a span and sent to a script each tick (Unreal's float, vector and
    /// colour tracks; Godot's `MethodTweener`).
    Value(TimelineValue),
    /// A script call at one time (Unreal's event track; Godot's `CallbackTweener`).
    Event(TimelineEvent),
}

impl TimelineTrack {
    /// The track's span on the timeline: (start, duration).
    pub fn span(&self) -> (f32, f32) {
        match self {
            Self::Property(p) => (p.tween.delay, p.tween.duration),
            Self::Value(v) => (v.start, v.duration),
            Self::Event(e) => (e.time, 0.0),
        }
    }

    fn check(&self) -> Result<(), String> {
        let (start, duration) = self.span();
        seconds("start", start)?;
        seconds("duration", duration)?;
        match self {
            Self::Property(p) => {
                finite("to", &p.tween.to)?;
                if let Some(from) = &p.tween.from {
                    finite("from", from)?;
                    same_len(from, &p.tween.to)?;
                }
                non_empty("component", &p.tween.component)?;
                non_empty("field", &p.tween.field)
            }
            Self::Value(v) => {
                finite("from", &v.from)?;
                finite("to", &v.to)?;
                same_len(&v.from, &v.to)?;
                non_empty("method", &v.method)
            }
            Self::Event(e) => non_empty("method", &e.method),
        }
    }
}

/// A property track: the tween's `delay` is its start on the timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct TimelineProperty {
    /// The field, its target and curve; `delay` is the start, `elapsed` is unused.
    pub tween: PropertyTween,
    /// The entity whose field it writes (none: the timeline's own).
    #[serde(default)]
    pub entity: Option<EntityId>,
    /// `to` is an offset from the start value (Godot's `as_relative`).
    #[serde(default)]
    pub relative: bool,
    /// Keep the start value across laps (Godot's `from`); otherwise each lap captures it anew.
    #[serde(default)]
    pub keep_from: bool,
}

/// A value track: `from` eased to `to`, sent as [`TweenStep`] each tick it is active.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct TimelineValue {
    /// The script method it calls (the signal's `method`).
    pub method: String,
    /// The entity the signal is raised on (none: the timeline's own).
    #[serde(default)]
    pub entity: Option<EntityId>,
    /// Seconds into the lap it starts.
    pub start: f32,
    /// Seconds it lasts (0 jumps).
    pub duration: f32,
    /// Start value (1 number for a float track, 3 a vector, 4 a colour).
    pub from: Vec<f32>,
    /// End value, as long as `from`.
    pub to: Vec<f32>,
    /// The curve's shape.
    #[serde(default)]
    pub transition: Transition,
    /// Which end the shape applies to.
    #[serde(default)]
    pub ease: Ease,
}

/// An event track key: [`TweenCallback`] when the timeline crosses `time`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct TimelineEvent {
    /// The script method it calls (the signal's `method`).
    pub method: String,
    /// The entity the signal is raised on (none: the timeline's own).
    #[serde(default)]
    pub entity: Option<EntityId>,
    /// Seconds into the lap.
    pub time: f32,
    /// Bound arguments, as the script wrote them (Godot's `Callable.bind`; JSON by convention).
    #[serde(default)]
    pub args: String,
}

/// What a [`TweenControl`] does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum TweenOp {
    /// Adds the timeline (replacing one with its id).
    Start(Timeline),
    /// Plays forward from where it is (Unreal's `Play`, Godot's `play`).
    Play,
    /// Plays backward from where it is (Unreal's `Reverse`).
    Reverse,
    /// Holds where it is (Unreal's `Stop`, Godot's `pause`).
    Pause,
    /// Holds at the start of its first lap (Godot's `stop`).
    Stop,
    /// Removes it (Godot's `kill`); nothing more is sent.
    Kill,
    /// Jumps to seconds into the lap (Unreal's `SetPlaybackPosition`); tracks write there.
    Seek(f32),
    /// Sets the play rate (Unreal's `SetPlayRate`, Godot's `set_speed_scale`).
    SetPlayRate(f32),
}

/// Raised by a script on a timeline's entity to start or drive it; applied next tick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(signal, category = "Animation")]
#[serde(deny_unknown_fields)]
pub struct TweenControl {
    /// The timeline's handle.
    pub timeline: u64,
    /// What to do.
    pub op: TweenOp,
}

/// Raised on a value track's entity each tick it is active, with the eased value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(signal, category = "Animation")]
#[serde(deny_unknown_fields)]
pub struct TweenStep {
    /// The timeline's handle.
    pub timeline: u64,
    /// The track's method.
    pub method: String,
    /// The eased value.
    pub value: Vec<f32>,
}

/// Raised on an event's entity when its timeline crosses it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(signal, category = "Animation")]
#[serde(deny_unknown_fields)]
pub struct TweenCallback {
    /// The timeline's handle.
    pub timeline: u64,
    /// The event's method.
    pub method: String,
    /// Its bound arguments.
    pub args: String,
}

/// Raised on a timeline's entity when its last lap ends (Godot's `Tween.finished`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(signal, category = "Animation")]
#[serde(deny_unknown_fields)]
pub struct TweenFinished {
    /// The timeline's handle.
    pub timeline: u64,
}

/// What [`TweenBuilder`]'s tweener modifiers change: the last tweener added.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Last {
    None,
    Track(usize),
    Interval,
}

/// Lays Godot `Tween` steps out on a [`Timeline`]: tweeners added one after another run in
/// sequence; `parallel`/`set_parallel` put them in the current step; a step lasts as long as its
/// longest tweener (delay included). Bad arguments are kept and returned by [`Self::build`].
#[derive(Debug, Clone)]
pub struct TweenBuilder {
    timeline: Timeline,
    step_start: f32,
    step_end: f32,
    step_used: bool,
    all_parallel: bool,
    next_parallel: bool,
    transition: Transition,
    ease: Ease,
    last: Last,
    error: Option<String>,
}

impl TweenBuilder {
    /// An empty tween with handle `id` (Godot's `create_tween`).
    pub fn new(id: u64) -> Self {
        Self {
            timeline: Timeline {
                id,
                ..Timeline::default()
            },
            step_start: 0.0,
            step_end: 0.0,
            step_used: false,
            all_parallel: false,
            next_parallel: false,
            transition: Transition::default(),
            ease: Ease::default(),
            last: Last::None,
            error: None,
        }
    }

    /// The handle.
    pub fn id(&self) -> u64 {
        self.timeline.id
    }

    /// Eases `entity`'s (none: the owner's) `component` field at JSON pointer `field` to `to`.
    pub fn tween_property(
        &mut self,
        entity: Option<EntityId>,
        component: &str,
        field: &str,
        to: &[f32],
        duration: f32,
    ) -> &mut Self {
        let start = self.place(duration);
        let mut tween = PropertyTween::new(component, field, to.to_vec(), duration);
        (tween.delay, tween.transition, tween.ease) = (start, self.transition, self.ease);
        self.push(TimelineTrack::Property(TimelineProperty {
            tween,
            entity,
            relative: false,
            keep_from: false,
        }))
    }

    /// Calls `method` on `entity` (none: the owner) each tick with `from` eased to `to`.
    pub fn tween_method(
        &mut self,
        entity: Option<EntityId>,
        method: &str,
        from: &[f32],
        to: &[f32],
        duration: f32,
    ) -> &mut Self {
        let start = self.place(duration);
        self.push(TimelineTrack::Value(TimelineValue {
            method: method.to_owned(),
            entity,
            start,
            duration,
            from: from.to_vec(),
            to: to.to_vec(),
            transition: self.transition,
            ease: self.ease,
        }))
    }

    /// Calls `method` on `entity` (none: the owner) once, with `args` bound.
    pub fn tween_callback(
        &mut self,
        entity: Option<EntityId>,
        method: &str,
        args: &str,
    ) -> &mut Self {
        let time = self.place(0.0);
        self.push(TimelineTrack::Event(TimelineEvent {
            method: method.to_owned(),
            entity,
            time,
            args: args.to_owned(),
        }))
    }

    /// Waits `seconds` (Godot's `tween_interval`).
    pub fn tween_interval(&mut self, seconds: f32) -> &mut Self {
        self.check_seconds("interval", seconds);
        self.place(seconds);
        self.last = Last::Interval;
        self
    }

    /// The last tweener's curve shape (Godot's `Tweener.set_trans`).
    pub fn trans(&mut self, transition: Transition) -> &mut Self {
        self.with_last(|t| match t {
            TimelineTrack::Property(p) => p.tween.transition = transition,
            TimelineTrack::Value(v) => v.transition = transition,
            TimelineTrack::Event(_) => {}
        })
    }

    /// The last tweener's ease (Godot's `Tweener.set_ease`).
    pub fn ease(&mut self, ease: Ease) -> &mut Self {
        self.with_last(|t| match t {
            TimelineTrack::Property(p) => p.tween.ease = ease,
            TimelineTrack::Value(v) => v.ease = ease,
            TimelineTrack::Event(_) => {}
        })
    }

    /// Starts the last tweener `seconds` into its step (Godot's `Tweener.set_delay`).
    pub fn delay(&mut self, seconds: f32) -> &mut Self {
        if !self.check_seconds("delay", seconds) {
            return self;
        }
        let Last::Track(i) = self.last else {
            return self.fail("set_delay needs a property, method or callback tweener before it");
        };
        let start = self.step_start + seconds;
        let end = match &mut self.timeline.tracks[i] {
            TimelineTrack::Property(p) => {
                p.tween.delay = start;
                start + p.tween.duration
            }
            TimelineTrack::Value(v) => {
                v.start = start;
                start + v.duration
            }
            TimelineTrack::Event(e) => {
                e.time = start;
                start
            }
        };
        self.extend(end);
        self
    }

    /// The last property tweener starts from `value`, every lap (Godot's `from`).
    pub fn from(&mut self, value: &[f32]) -> &mut Self {
        self.with_property(|p| {
            p.tween.from = Some(value.to_vec());
            p.keep_from = true;
        })
    }

    /// The last property tweener keeps the start value it captures first (Godot's
    /// `from_current`, captured when it first starts rather than when it is made).
    pub fn from_current(&mut self) -> &mut Self {
        self.with_property(|p| p.keep_from = true)
    }

    /// The last property tweener's target is an offset (Godot's `as_relative`).
    pub fn relative(&mut self) -> &mut Self {
        self.with_property(|p| p.relative = true)
    }

    /// The curve shape of tweeners added after this (Godot's `Tween.set_trans`).
    pub fn set_trans(&mut self, transition: Transition) -> &mut Self {
        self.transition = transition;
        self
    }

    /// The ease of tweeners added after this (Godot's `Tween.set_ease`).
    pub fn set_ease(&mut self, ease: Ease) -> &mut Self {
        self.ease = ease;
        self
    }

    /// Tweeners added after this run together, unless `chain`ed (Godot's `set_parallel`).
    pub fn set_parallel(&mut self, parallel: bool) -> &mut Self {
        self.all_parallel = parallel;
        self
    }

    /// The next tweener runs with the current step (Godot's `parallel`).
    pub fn parallel(&mut self) -> &mut Self {
        self.next_parallel = true;
        self
    }

    /// The next tweener starts a new step (Godot's `chain`).
    pub fn chain(&mut self) -> &mut Self {
        self.next_parallel = false;
        self.new_step();
        self
    }

    /// Plays `loops` times; 0 loops forever (Godot's `set_loops`).
    pub fn set_loops(&mut self, loops: u32) -> &mut Self {
        self.timeline.loops = loops;
        self
    }

    /// The play rate (Godot's `set_speed_scale`); must be finite and above 0.
    pub fn set_speed_scale(&mut self, rate: f32) -> &mut Self {
        if !(rate.is_finite() && rate > 0.0) {
            return self.fail(&format!(
                "speed scale must be finite and above 0, not {rate}"
            ));
        }
        self.timeline.play_rate = rate;
        self
    }

    /// Advance in unscaled time (Godot's `set_ignore_time_scale`).
    pub fn set_ignore_time_scale(&mut self, ignore: bool) -> &mut Self {
        self.timeline.ignore_time_dilation = ignore;
        self
    }

    /// When it advances while the game is paused (Godot's `set_pause_mode`).
    pub fn set_pause_mode(&mut self, pause: TimelinePause) -> &mut Self {
        self.timeline.pause = pause;
        self
    }

    /// Kept, stopped at its end, when it finishes (Unreal's timeline behaviour).
    pub fn keep_when_finished(&mut self) -> &mut Self {
        self.timeline.keep_when_finished = true;
        self
    }

    /// The laid-out timeline, or the first bad argument.
    pub fn build(&self) -> Result<Timeline, String> {
        if let Some(e) = &self.error {
            return Err(e.clone());
        }
        if self.last == Last::None {
            return Err("a tween needs at least one tweener".into());
        }
        let mut timeline = self.timeline.clone();
        timeline.length = self.step_end;
        timeline.check()?;
        Ok(timeline)
    }

    /// Where the next tweener of `duration` starts; opens a step unless it runs in parallel.
    fn place(&mut self, duration: f32) -> f32 {
        let parallel = self.all_parallel || std::mem::take(&mut self.next_parallel);
        if !parallel {
            self.new_step();
        }
        self.step_used = true;
        self.extend(self.step_start + duration);
        self.step_start
    }

    fn new_step(&mut self) {
        if self.step_used {
            self.step_start = self.step_end;
            self.step_used = false;
        }
    }

    fn extend(&mut self, end: f32) {
        if end.is_finite() {
            self.step_end = self.step_end.max(end);
        }
    }

    fn push(&mut self, track: TimelineTrack) -> &mut Self {
        self.timeline.tracks.push(track);
        self.last = Last::Track(self.timeline.tracks.len() - 1);
        self
    }

    fn with_last(&mut self, f: impl FnOnce(&mut TimelineTrack)) -> &mut Self {
        match self.last {
            Last::Track(i) => f(&mut self.timeline.tracks[i]),
            _ => return self.fail("a tweener modifier needs a tweener before it"),
        }
        self
    }

    fn with_property(&mut self, f: impl FnOnce(&mut TimelineProperty)) -> &mut Self {
        match self.last {
            Last::Track(i) => match &mut self.timeline.tracks[i] {
                TimelineTrack::Property(p) => f(p),
                _ => return self.fail("from and as_relative apply to property tweeners"),
            },
            _ => return self.fail("from and as_relative need a property tweener before them"),
        }
        self
    }

    fn check_seconds(&mut self, what: &str, s: f32) -> bool {
        match seconds(what, s) {
            Ok(()) => true,
            Err(e) => {
                self.fail(&e);
                false
            }
        }
    }

    fn fail(&mut self, message: &str) -> &mut Self {
        self.error.get_or_insert_with(|| message.to_owned());
        self
    }
}

fn seconds(what: &str, s: f32) -> Result<(), String> {
    if s.is_finite() && s >= 0.0 {
        Ok(())
    } else {
        Err(format!("{what} must be finite and non-negative, not {s}"))
    }
}

fn finite(what: &str, values: &[f32]) -> Result<(), String> {
    match values.iter().position(|v| !v.is_finite()) {
        Some(i) => Err(format!("{what}[{i}] is not finite")),
        None => Ok(()),
    }
}

fn same_len(from: &[f32], to: &[f32]) -> Result<(), String> {
    if from.len() == to.len() {
        Ok(())
    } else {
        Err(format!("from has {} numbers, to {}", from.len(), to.len()))
    }
}

fn non_empty(what: &str, s: &str) -> Result<(), String> {
    if s.is_empty() {
        Err(format!("{what} must not be empty"))
    } else {
        Ok(())
    }
}
