//! One graph evaluation: each node advances by its dt and writes a full pose, returning its
//! playback. Blends are local-space weighted sums, nlerped (Unreal's, ADR-0282 point 1); state
//! machines follow Godot's switch and advance modes, with Unreal's `AtEnd` timing (point 6).

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};

use concordia_assets::anim_graph_expr::ParamValues;
use concordia_assets::{AdvanceMode, SwitchMode};

use crate::clip::BoundClip;
use crate::clip_window::Window;
use crate::events::{AnimEvent, Crossing};
use crate::fade::BoundFade;
use crate::graph::{BoundGraph, Edge, GraphSeed, Input, Machine, Mix, Node, Restart};
use crate::graph_params::GraphParams;
use crate::graph_player::{AnimGraphPlayer, ExpressionError, ExpressionResult, NodeState};
use crate::player::advance;
use crate::pose::{Pose, PoseBlend};
use crate::skeleton::Skeleton;

/// Where a node's playback is after this tick.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Playback {
    /// Seconds into the playing clip.
    pub(crate) position: f32,
    /// Seconds left before the clip's end.
    pub(crate) remaining: f32,
    /// The clip reached its end (or wrapped) this tick.
    pub(crate) ended: bool,
    /// The clip loops, so `ended` is a wrap; it counts as an end only with `break_loop_at_end`.
    pub(crate) looping: bool,
}

impl Playback {
    /// Whether this tick's end counts: always for a clip that doesn't loop, for a wrap only when
    /// `break_loop_at_end` (Godot).
    pub(crate) fn ends(&self, break_loop_at_end: bool) -> bool {
        self.ended && (!self.looping || break_loop_at_end)
    }

    /// Whether `AtEnd` edge `e` may fire (Unreal's automatic rule, ADR-0282 point 6): an end that
    /// counts was reached, or at most its trigger time is left in the current cycle.
    pub(crate) fn near_end(&self, e: &Edge) -> bool {
        self.ends(e.break_loop_at_end) || self.remaining_until_end(e.break_loop_at_end) <= e.trigger
    }

    /// Seconds left before an end that counts (infinite for a loop that never ends).
    pub(crate) fn remaining_until_end(&self, break_loop_at_end: bool) -> f32 {
        if self.looping && !break_loop_at_end {
            f32::INFINITY
        } else {
            self.remaining
        }
    }
}

/// One clip event crossed this evaluation, or (traced) one node visit, before shares are known.
#[derive(Debug, Clone, Copy)]
struct Fired {
    /// How far through its clip's step it was crossed.
    at: f32,
    /// The clip node (a visit: the node visited).
    node: usize,
    /// Index into the clip's events (none: a node visit, recorded when tracing).
    event: Option<usize>,
    /// The clip's share of the output pose.
    weight: f32,
}

/// A TimeSeek request being carried out: clips evaluated under it jump to `to`.
#[derive(Debug, Clone, Copy)]
struct Seek {
    /// Seconds (≥ 0) to seek to.
    to: f32,
    /// Fire the events between each clip's old and new times.
    explicit_elapse: bool,
}

/// One evaluation's inputs (the graph, the player's parameters and the skeleton), the clip
/// events it crosses and the seek requests it uses.
pub(crate) struct Eval<'a> {
    graph: &'a BoundGraph,
    player: &'a AnimGraphPlayer,
    skeleton: &'a Skeleton,
    seed: &'a GraphSeed,
    fired: RefCell<Vec<Fired>>,
    /// The innermost TimeSeek seeking now, if any.
    seek: Cell<Option<Seek>>,
    /// Seek request parameters used this evaluation.
    used_seeks: RefCell<Vec<String>>,
    /// Int parameters the graph writes back (auto-advance's `select`, G7).
    ints: RefCell<BTreeMap<String, i32>>,
    /// Record each node visit, to report node weights (previews only).
    trace: bool,
}

/// A one-shot's request this tick: one at most, abort over fade-out over fire (Godot's one
/// `request` enum).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShotRequest {
    None,
    Fire,
    Abort,
    FadeOut,
}

/// Seconds under which a pending autorestart counts as due (f32 countdowns drift by ~1e-6).
const DUE: f32 = 1e-4;

impl<'a> Eval<'a> {
    pub(crate) fn new(
        graph: &'a BoundGraph,
        player: &'a AnimGraphPlayer,
        skeleton: &'a Skeleton,
        seed: &'a GraphSeed,
    ) -> Self {
        Self {
            graph,
            player,
            skeleton,
            seed,
            fired: RefCell::new(Vec::new()),
            seek: Cell::new(None),
            used_seeks: RefCell::new(Vec::new()),
            ints: RefCell::new(BTreeMap::new()),
            trace: false,
        }
    }

    /// Records node visits too, so [`Self::weights`] can report each node's share.
    pub(crate) fn traced(mut self) -> Self {
        self.trace = true;
        self
    }

    /// Each node's share of the output pose this evaluation (traced evaluations; 0 when unvisited).
    pub(crate) fn weights(&self) -> Vec<f32> {
        let mut weights = vec![0.0; self.graph.nodes.len()];
        for f in self.fired.borrow().iter().filter(|f| f.event.is_none()) {
            weights[f.node] += f.weight;
        }
        weights
    }

    /// The seek request parameters this evaluation used (to reset to −1).
    pub(crate) fn used_seeks(&self) -> Vec<String> {
        self.used_seeks.take()
    }

    /// The int parameters this evaluation wrote, to store in the player.
    pub(crate) fn written_ints(&self) -> BTreeMap<String, i32> {
        self.ints.take()
    }

    /// The events crossed so far with a share above 0, in firing order: when in the step, then
    /// node (name order), then the clip's own order.
    pub(crate) fn events(self) -> Vec<AnimEvent> {
        let mut fired: Vec<(usize, Fired)> =
            self.fired.into_inner().into_iter().enumerate().collect();
        fired.retain(|(_, f)| f.event.is_some() && f.weight > 0.0);
        fired.sort_by(|(i, a), (j, b)| {
            a.at.total_cmp(&b.at)
                .then(a.node.cmp(&b.node))
                .then(i.cmp(j))
        });
        fired
            .into_iter()
            .filter_map(|(_, f)| {
                let Node::Clip {
                    clip, reference, ..
                } = &self.graph.nodes[f.node]
                else {
                    return None;
                };
                let event = clip.events().get(f.event?)?;
                Some(AnimEvent {
                    name: event.name.clone(),
                    clip: reference.clone(),
                    node: Some(self.graph.names[f.node].clone()),
                    time: event.time,
                    weight: f.weight,
                })
            })
            .collect()
    }

    /// Records clip node `n`'s crossings at full share (parents scale them).
    fn record(&self, n: usize, crossed: Vec<Crossing>) {
        self.fired
            .borrow_mut()
            .extend(crossed.into_iter().map(|c| Fired {
                at: c.at,
                node: n,
                event: Some(c.event),
                weight: 1.0,
            }));
    }

    /// Events recorded so far (where a child's begin).
    fn mark(&self) -> usize {
        self.fired.borrow().len()
    }

    /// Multiplies the shares of the events recorded in `range` by `share`.
    fn scale(&self, range: std::ops::Range<usize>, share: f32) {
        if let Some(fired) = self.fired.borrow_mut().get_mut(range) {
            fired.iter_mut().for_each(|f| f.weight *= share);
        }
    }

    /// Node `n` evaluated with `share` of its parent's pose.
    fn shared(
        &self,
        n: usize,
        share: f32,
        dt: f32,
        state: &mut [NodeState],
        out: &mut Pose,
    ) -> Playback {
        let from = self.mark();
        let playback = self.node(n, dt, state, out);
        self.scale(from..self.mark(), share);
        playback
    }

    /// Advances node `n` by `dt` and writes its pose to `out`.
    pub(crate) fn node(
        &self,
        n: usize,
        dt: f32,
        state: &mut [NodeState],
        out: &mut Pose,
    ) -> Playback {
        if self.trace {
            self.fired.borrow_mut().push(Fired {
                at: 0.0,
                node: n,
                event: None,
                weight: 1.0,
            });
        }
        if let (Some(seek), Node::Clip { clip, looping, .. }) =
            (self.seek.get(), &self.graph.nodes[n])
        {
            return self.seek_clip(n, clip, *looping, seek, &mut state[n], out);
        }
        match &self.graph.nodes[n] {
            Node::Clip { clip, looping, .. } => {
                let window = self.window(n, clip, *looping);
                self.play_clip(n, clip, window, dt, &mut state[n], out)
            }
            Node::Blend2 { a, b, amount, mask } => {
                let w = self.float(amount).clamp(0.0, 1.0);
                // A filtered blend leaves its first input driving every bone outside the filter.
                let share_a = if mask.is_some() { 1.0 } else { 1.0 - w };
                let pa = self.shared(*a, share_a, dt, state, out);
                let mut other = Pose::default();
                let pb = self.shared(*b, w, dt, state, &mut other);
                nlerp(out, &other, w, mask.as_deref());
                if w > 0.5 { pb } else { pa }
            }
            Node::BlendN { inputs, weights } => self.blend_n(inputs, weights, dt, state, out),
            Node::OneShot { .. } => self.one_shot(n, dt, state, out),
            Node::TimeScale { input, scale } => {
                let scaled = dt * self.float(scale);
                self.node(*input, scaled, state, out)
            }
            Node::TimeSeek {
                input,
                request,
                explicit_elapse,
            } => self.time_seek(*input, request, *explicit_elapse, dt, state, out),
            Node::Transition { .. } => self.transition(n, dt, state, out),
            Node::Machine(m) => self.machine(n, m, dt, state, out),
        }
    }

    /// Clip node `n`'s window: the custom timeline the player sets for it, or the whole clip.
    fn window(&self, n: usize, clip: &BoundClip, looping: bool) -> Window {
        let timeline = match self.player.timelines.is_empty() {
            true => None,
            false => self.player.timelines.get(&self.graph.names[n]),
        };
        Window::new(timeline, clip.duration(), looping)
    }

    /// Clip node `n` advanced by `dt` over its `window`, its pose written to `out`.
    fn play_clip(
        &self,
        n: usize,
        clip: &BoundClip,
        window: Window,
        dt: f32,
        s: &mut NodeState,
        out: &mut Pose,
    ) -> Playback {
        let (length, looping) = (window.length(), window.looping());
        self.record(n, window.crossed(clip.events(), s.time, dt));
        let raw = s.time + dt;
        s.time = advance(s.time, dt, length, looping);
        let ended = if looping {
            length > 0.0 && !(0.0..length).contains(&raw)
        } else if dt >= 0.0 {
            s.time >= length
        } else {
            s.time <= 0.0
        };
        self.pose_at(clip, window.clip_time(s.time), out);
        Playback {
            position: s.time,
            remaining: length - s.time,
            ended,
            looping,
        }
    }

    /// `out` = the rest pose with `clip` sampled at `time`.
    fn pose_at(&self, clip: &BoundClip, time: f32, out: &mut Pose) {
        self.skeleton.reset(out);
        let sampled = clip.sample(time, out);
        debug_assert!(sampled.is_ok(), "the rest pose fits its skeleton");
    }

    /// Godot's time seek: a request ≥ 0 seeks every clip the input plays this tick, taking no
    /// time (dt 0 below it); it is then used up. A negative request plays the input on.
    fn time_seek(
        &self,
        input: usize,
        request: &str,
        explicit_elapse: bool,
        dt: f32,
        state: &mut [NodeState],
        out: &mut Pose,
    ) -> Playback {
        let to = self.float(request);
        if to.is_sign_negative() && to != 0.0 {
            return self.node(input, dt, state, out);
        }
        self.used_seeks.borrow_mut().push(request.to_owned());
        let outer = self.seek.replace(Some(Seek {
            to,
            explicit_elapse,
        }));
        let playback = self.node(input, 0.0, state, out);
        self.seek.set(outer);
        playback
    }

    /// Clip node `n` jumped to the seek's time (wrapped, or clamped to its end); with
    /// `explicit_elapse` the events from its old time to the new one fire, as a step would.
    fn seek_clip(
        &self,
        n: usize,
        clip: &BoundClip,
        looping: bool,
        seek: Seek,
        s: &mut NodeState,
        out: &mut Pose,
    ) -> Playback {
        let window = self.window(n, clip, looping);
        let (length, looping) = (window.length(), window.looping());
        let to = advance(0.0, seek.to, length, looping);
        if seek.explicit_elapse {
            self.record(n, window.crossed(clip.events(), s.time, to - s.time));
        }
        s.time = to;
        self.pose_at(clip, window.clip_time(to), out);
        Playback {
            position: to,
            remaining: length - to,
            ended: !looping && to >= length,
            looping,
        }
    }

    /// One N-way weighted sum of every input (ADR-0282 point 1): weights clamped to 0..=1 and not
    /// renormalized; all zero plays the first input in full.
    fn blend_n(
        &self,
        inputs: &[usize],
        weights: &[String],
        dt: f32,
        state: &mut [NodeState],
        out: &mut Pose,
    ) -> Playback {
        let mut w: Vec<f32> = weights
            .iter()
            .map(|p| self.float(p).clamp(0.0, 1.0))
            .collect();
        if w.iter().all(|x| *x == 0.0)
            && let Some(first) = w.first_mut()
        {
            *first = 1.0;
        }
        let mut blend = PoseBlend::new(self.skeleton.len());
        let mut heaviest = (f32::MIN, Playback::default());
        for (input, weight) in inputs.iter().zip(&w) {
            let mut pose = Pose::default();
            let playback = self.shared(*input, *weight, dt, state, &mut pose);
            if *weight > heaviest.0 {
                heaviest = (*weight, playback);
            }
            let added = blend.add(&pose, *weight);
            debug_assert!(added.is_ok(), "every node writes a full pose: {added:?}");
        }
        *out = blend.finish();
        heaviest.1
    }

    /// Godot's one-shot: fires on its trigger, fades in from the start and out to the shot's end;
    /// aborts, fades out on request from the current weight (ADR-0282), and replays itself.
    fn one_shot(&self, n: usize, dt: f32, state: &mut [NodeState], out: &mut Pose) -> Playback {
        let Node::OneShot {
            base,
            shot,
            fade_in,
            fade_out,
            fade_in_curve,
            fade_out_curve,
            break_loop_at_end,
            mask,
            autorestart,
            mix,
            ..
        } = &self.graph.nodes[n]
        else {
            unreachable!("called for one-shots");
        };
        let request = self.shot_request(n);
        self.apply_shot_request(n, request, *shot, state);
        if request == ShotRequest::None {
            self.count_down_restart(n, *shot, dt, state);
        }
        let base_events = self.mark();
        let playback = self.node(*base, dt, state, out);
        if !state[n].active {
            return playback;
        }
        state[n].time += dt.abs();
        let mut overlay = Pose::default();
        let shot_events = self.mark();
        let shot_playback = self.node(*shot, dt, state, &mut overlay);
        let w_in = ramp(state[n].time, *fade_in);
        let w_out = ramp(
            shot_playback.remaining_until_end(*break_loop_at_end),
            *fade_out,
        );
        // The lower ramp wins, shaped by its own curve (v1's one curve: shape(min)).
        let natural = if w_in <= w_out {
            fade_in_curve.weight(w_in)
        } else {
            fade_out_curve.weight(w_out)
        };
        if request == ShotRequest::FadeOut && state[n].fading_out.is_none() {
            state[n].fading_out = Some(natural.clamp(0.0, 1.0));
            state[n].fade = 0.0;
        }
        let (w, faded) = match state[n].fading_out {
            Some(from) => {
                state[n].fade += dt.abs();
                let left = fade_left(state[n].fade, *fade_out);
                (natural.min(from * fade_out_curve.weight(left)), left <= 0.0)
            }
            None => (natural, false),
        };
        // Shares are the node's blend this tick (also on the tick the shot ends); a filtered or
        // additive shot leaves its base the whole pose.
        let keeps_base = mask.is_some() || matches!(mix, Mix::Add { .. });
        self.scale(
            base_events..shot_events,
            if keeps_base { 1.0 } else { 1.0 - w },
        );
        self.scale(shot_events..self.mark(), w);
        if faded || shot_playback.ends(*break_loop_at_end) {
            self.end_shot(n, *autorestart, state);
            return playback;
        }
        mix.apply(out, &overlay, w, mask.as_deref());
        playback
    }

    /// One-shot `n`'s request this tick.
    fn shot_request(&self, n: usize) -> ShotRequest {
        let Node::OneShot {
            request,
            abort,
            fade_out_request,
            ..
        } = &self.graph.nodes[n]
        else {
            return ShotRequest::None;
        };
        let fired = |t: &Option<String>| t.as_deref().is_some_and(|t| self.fired(t));
        if fired(abort) {
            ShotRequest::Abort
        } else if fired(fade_out_request) {
            ShotRequest::FadeOut
        } else if self.fired(request) {
            ShotRequest::Fire
        } else {
            ShotRequest::None
        }
    }

    /// An abort stops the shot and its pending replay; a fire starts it; a fade-out request with
    /// nothing playing cancels a pending replay (Godot; with a shot playing, it fades later).
    fn apply_shot_request(
        &self,
        n: usize,
        request: ShotRequest,
        shot: usize,
        state: &mut [NodeState],
    ) {
        match request {
            ShotRequest::Abort => {
                stop_shot(&mut state[n]);
                state[n].restart_in = None;
            }
            ShotRequest::FadeOut if !state[n].active => state[n].restart_in = None,
            ShotRequest::Fire => self.start_shot(n, shot, state),
            ShotRequest::FadeOut | ShotRequest::None => {}
        }
    }

    /// A pending replay starts once due, else counts down by `dt`.
    fn count_down_restart(&self, n: usize, shot: usize, dt: f32, state: &mut [NodeState]) {
        match state[n].restart_in {
            Some(left) if left <= DUE => self.start_shot(n, shot, state),
            Some(left) => state[n].restart_in = Some((left - dt.abs()).max(0.0)),
            None => {}
        }
    }

    /// Plays one-shot `n`'s shot from its start.
    fn start_shot(&self, n: usize, shot: usize, state: &mut [NodeState]) {
        self.reset(shot, state);
        let s = &mut state[n];
        s.active = true;
        s.time = 0.0;
        s.fading_out = None;
        s.fade = 0.0;
        s.restart_in = None;
        s.fires = s.fires.saturating_add(1);
    }

    /// The shot ended (or faded out): it stops, and an autorestart arms its replay.
    fn end_shot(&self, n: usize, autorestart: Option<Restart>, state: &mut [NodeState]) {
        let s = &mut state[n];
        stop_shot(s);
        s.restart_in = autorestart.map(|r| r.delay + r.random * self.seed.draw(n, s.fires));
    }

    /// Godot's transition node: switches to the input its int parameter names, cross-fading;
    /// restarts the current input on a transition to self; auto-advances after one play.
    fn transition(&self, n: usize, dt: f32, state: &mut [NodeState], out: &mut Pose) -> Playback {
        let Node::Transition {
            inputs,
            select,
            xfade,
            curve,
            allow_transition_to_self,
            request,
        } = &self.graph.nodes[n]
        else {
            unreachable!("called for transitions");
        };
        let selected = u32::try_from(self.int(select))
            .ok()
            .filter(|i| (*i as usize) < inputs.len());
        let pending = state[n].pending.take();
        let again =
            request.as_deref().is_some_and(|r| self.fired(r)) || pending == Some(state[n].current);
        match selected.filter(|to| *to != state[n].current) {
            Some(to) => self.switch_input(n, inputs, to, *xfade, state),
            None if again && *allow_transition_to_self => self.restart_input(n, inputs, state),
            None => {}
        }
        let current = inputs[state[n].current as usize].node;
        let destination = self.mark();
        let playback = self.node(current, dt, state, out);
        if let Some(previous) = state[n].previous {
            let previous = inputs[previous as usize].node;
            let source = self.mark();
            let share = self.fade_from(n, previous, *xfade, curve, dt, state, out);
            self.scale(destination..source, share);
        }
        self.auto_advance(n, inputs, select, *xfade, &playback, state);
        playback
    }

    /// Transition node `n` switches to input `to`, fading the current one out over `xfade`.
    fn switch_input(
        &self,
        n: usize,
        inputs: &[Input],
        to: u32,
        xfade: f32,
        state: &mut [NodeState],
    ) {
        let s = &mut state[n];
        s.previous = (xfade > 0.0).then_some(s.current);
        s.fade = 0.0;
        s.current = to;
        let input = inputs[to as usize];
        if input.reset {
            self.reset(input.node, state);
        }
    }

    /// A transition to self (Godot): any cross-fade ends now, and the input restarts if it resets.
    fn restart_input(&self, n: usize, inputs: &[Input], state: &mut [NodeState]) {
        let s = &mut state[n];
        s.previous = None;
        s.fade = 0.0;
        let input = inputs[s.current as usize];
        if input.reset {
            self.reset(input.node, state);
        }
    }

    /// Once the current input's end (as its `break_loop_at_end` counts it) is within the
    /// cross-fade, asks for the next input (after the last, the first): it is written to `select`
    /// and taken next tick (Godot; G7). Not while a cross-fade is still running.
    fn auto_advance(
        &self,
        n: usize,
        inputs: &[Input],
        select: &str,
        xfade: f32,
        playback: &Playback,
        state: &mut [NodeState],
    ) {
        let s = &mut state[n];
        let input = inputs[s.current as usize];
        if !input.auto_advance || s.previous.is_some() {
            return;
        }
        let breaks = input.break_loop_at_end;
        if !(playback.ends(breaks) || playback.remaining_until_end(breaks) <= xfade) {
            return;
        }
        let next = (s.current + 1) % u32::try_from(inputs.len()).unwrap_or(u32::MAX);
        s.pending = Some(next);
        self.write_int(select, i32::try_from(next).unwrap_or(i32::MAX));
    }

    /// Blends `out` (the destination) over the fading-out node, or ends the fade; returns the
    /// destination's share (the source's events get the rest).
    #[allow(clippy::too_many_arguments, reason = "one fade step's inputs")]
    fn fade_from(
        &self,
        n: usize,
        from: usize,
        xfade: f32,
        curve: &BoundFade,
        dt: f32,
        state: &mut [NodeState],
        out: &mut Pose,
    ) -> f32 {
        state[n].fade += dt.abs();
        let w = if xfade > 0.0 {
            state[n].fade / xfade
        } else {
            1.0
        };
        if w >= 1.0 {
            state[n].previous = None;
            state[n].via = None;
            return 1.0;
        }
        let share = curve.weight(w);
        let mut old = Pose::default();
        self.shared(from, 1.0 - share, dt, state, &mut old);
        nlerp(&mut old, out, share, None);
        std::mem::swap(out, &mut old);
        share
    }

    /// Godot's state machine: resolve travel, take at most one transition, play the state.
    fn machine(
        &self,
        n: usize,
        m: &Machine,
        dt: f32,
        state: &mut [NodeState],
        out: &mut Pose,
    ) -> Playback {
        self.request_travel(n, m, state);
        self.transitions(n, m, state);
        let current = m.nodes[state[n].current as usize];
        let destination = self.mark();
        let playback = self.node(current, dt, state, out);
        if let (Some(previous), Some(via)) = (state[n].previous, state[n].via) {
            let edge = &m.edges[via as usize];
            let from = m.nodes[previous as usize];
            let source = self.mark();
            let share = self.fade_from(n, from, edge.xfade, &edge.curve, dt, state, out);
            self.scale(destination..source, share);
        }
        state[n].ended = playback.ended;
        state[n].looping = playback.looping;
        state[n].position = playback.position;
        state[n].remaining = Some(playback.remaining);
        playback
    }

    /// A start request teleports (Godot's `start`, M21 21.39); else a travel request becomes a
    /// path, or a teleport when the target can't be reached.
    fn request_travel(&self, n: usize, m: &Machine, state: &mut [NodeState]) {
        let name = &self.graph.names[n];
        let index = |target: &String| {
            let to = m.states.iter().position(|s| s == target)?;
            Some(u32::try_from(to).unwrap_or(0))
        };
        if let Some(to) = self.player.start.get(name).and_then(index) {
            teleport(to, &mut state[n]);
            self.reset(m.nodes[to as usize], state);
            return;
        }
        let Some(to) = self.player.travel.get(name).and_then(index) else {
            return;
        };
        let s = &mut state[n];
        if to == s.current {
            s.path.clear();
            return;
        }
        match travel_path(m, s.current, to) {
            Some(path) => s.path = path,
            None => {
                teleport(to, s);
                self.reset(m.nodes[to as usize], state);
            }
        }
    }

    /// Takes up to `m.max_transitions` transitions in a chain, stopping after one that starts a
    /// cross-fade (Unreal's "Max Transitions Per Frame").
    fn transitions(&self, n: usize, m: &Machine, state: &mut [NodeState]) {
        state[n].expressions.clear();
        for _ in 0..m.max_transitions {
            let hop = self.advance_expressions(m, &mut state[n]);
            let Some(e) = self.choose(m, &mut state[n], hop) else {
                return;
            };
            self.take(n, m, e, state);
            if state[n].previous.is_some() {
                return;
            }
        }
    }

    /// Appends the advance expression of every `Auto` transition out of the current state to
    /// `s.expressions` (an error is false for this tick); returns where this state's results start.
    /// The list is reused, so allocates nothing once warm.
    fn advance_expressions(&self, m: &Machine, s: &mut NodeState) -> usize {
        let hop = s.expressions.len();
        let params = self.params();
        for (e, edge) in m.edges.iter().enumerate() {
            let Some(expression) = &edge.expression else {
                continue;
            };
            if edge.from != s.current || edge.advance != AdvanceMode::Auto {
                continue;
            }
            let outcome = expression.eval(&params);
            s.expressions.push(ExpressionResult {
                transition: u32::try_from(e).unwrap_or(u32::MAX),
                value: outcome.unwrap_or(false),
                error: outcome.err().map(ExpressionError::from),
            });
        }
        hop
    }

    /// The transition to take this tick: the next travel step, else the first `Auto` one whose
    /// condition and expression (in `s.expressions[hop..]`) hold; switch modes permitting.
    fn choose(&self, m: &Machine, s: &mut NodeState, hop: usize) -> Option<u32> {
        let last = Playback {
            ended: s.ended,
            looping: s.looping,
            remaining: s.remaining.unwrap_or(f32::INFINITY),
            ..Playback::default()
        };
        let allowed = |e: &Edge| e.switch != SwitchMode::AtEnd || last.near_end(e);
        if let Some(&next) = s.path.first() {
            let edge = &m.edges[next as usize];
            if edge.from != s.current {
                s.path.clear();
            } else if allowed(edge) {
                s.path.remove(0);
                return Some(next);
            } else {
                return None;
            }
        }
        m.by_priority.iter().copied().find(|e| {
            let edge = &m.edges[*e as usize];
            edge.from == s.current
                && edge.advance == AdvanceMode::Auto
                && edge.condition.as_deref().is_none_or(|c| self.condition(c))
                && (edge.expression.is_none() || expression_held(&s.expressions[hop..], *e))
                && allowed(edge)
        })
    }

    /// Enters edge `e`'s destination: the old state fades out; the new one resets or syncs.
    fn take(&self, n: usize, m: &Machine, e: u32, state: &mut [NodeState]) {
        let edge = &m.edges[e as usize];
        let s = &mut state[n];
        let position = s.position;
        s.previous = (edge.xfade > 0.0).then_some(s.current);
        s.via = s.previous.map(|_| e);
        s.fade = 0.0;
        s.current = edge.to;
        s.ended = false;
        let to = m.nodes[edge.to as usize];
        if edge.switch == SwitchMode::Sync {
            self.seek(to, position, state);
        } else if edge.reset {
            self.reset(to, state);
        }
    }

    /// Node `n` and everything it plays back to their starting playback; one-shots keep their
    /// own playback (see `reset_one_shot`).
    fn reset(&self, n: usize, state: &mut [NodeState]) {
        if let Node::OneShot {
            base,
            shot,
            abort_on_reset,
            ..
        } = &self.graph.nodes[n]
        {
            return self.reset_one_shot(n, *base, *shot, *abort_on_reset, state);
        }
        state[n] = self.graph.initial(n);
        if let Node::Clip { clip, looping, .. } = &self.graph.nodes[n]
            && self.window(n, clip, *looping).is_custom()
        {
            // A custom timeline restarts at its own start.
            state[n].time = 0.0;
        }
        for child in self.graph.nodes[n].children() {
            self.reset(child, state);
        }
    }

    /// A reset one-shot (Godot 4.7): a shot fading out on request stops, as does a playing one
    /// with `abort_on_reset`; otherwise it carries on where it was. Its base restarts, and its fire
    /// count and any pending replay are kept.
    fn reset_one_shot(
        &self,
        n: usize,
        base: usize,
        shot: usize,
        abort_on_reset: bool,
        state: &mut [NodeState],
    ) {
        if state[n].fading_out.is_some() || abort_on_reset {
            stop_shot(&mut state[n]);
        }
        self.reset(base, state);
        if !state[n].active {
            self.reset(shot, state);
        }
    }

    /// Every clip under node `n` to `position` seconds.
    fn seek(&self, n: usize, position: f32, state: &mut [NodeState]) {
        if let Node::Clip { clip, looping, .. } = &self.graph.nodes[n] {
            let window = self.window(n, clip, *looping);
            state[n].time = advance(0.0, position, window.length(), window.looping());
        }
        for child in self.graph.nodes[n].children() {
            self.seek(child, position, state);
        }
    }

    /// The player's parameter values over the graph's defaults.
    fn params(&self) -> GraphParams<'_> {
        GraphParams::new(&self.graph.parameters, self.player)
    }

    fn float(&self, name: &str) -> f32 {
        self.params().float(name).unwrap_or(0.0)
    }

    fn int(&self, name: &str) -> i32 {
        self.params().int(name).unwrap_or(0)
    }

    /// Writes int parameter `name` back to the player (after this evaluation).
    fn write_int(&self, name: &str, value: i32) {
        self.ints.borrow_mut().insert(name.to_owned(), value);
    }

    fn fired(&self, trigger: &str) -> bool {
        self.params().fired(trigger)
    }

    /// A bool parameter's value, or whether a trigger fired.
    fn condition(&self, name: &str) -> bool {
        let params = self.params();
        params.bool(name).unwrap_or_else(|| params.fired(name))
    }
}

impl Node {
    /// The nodes this one plays.
    pub(crate) fn children(&self) -> Vec<usize> {
        match self {
            Self::Clip { .. } => Vec::new(),
            Self::Blend2 { a, b, .. } => vec![*a, *b],
            Self::BlendN { inputs, .. } => inputs.clone(),
            Self::OneShot { base, shot, .. } => vec![*base, *shot],
            Self::TimeScale { input, .. } | Self::TimeSeek { input, .. } => vec![*input],
            Self::Transition { inputs, .. } => inputs.iter().map(|i| i.node).collect(),
            Self::Machine(m) => m.nodes.clone(),
        }
    }
}

/// Makes `to` a machine's current state at once, with no cross-fade or pending travel.
fn teleport(to: u32, s: &mut NodeState) {
    s.current = to;
    s.previous = None;
    s.via = None;
    s.path.clear();
    s.ended = false;
    s.remaining = None;
}

/// The fewest transitions from `from` to `to` that aren't disabled; ties go to the path whose
/// steps come first in (priority, file order). `None` if there is no path.
fn travel_path(m: &Machine, from: u32, to: u32) -> Option<Vec<u32>> {
    let mut via: Vec<Option<u32>> = vec![None; m.states.len()];
    let mut seen = vec![false; m.states.len()];
    seen[from as usize] = true;
    let mut queue = VecDeque::from([from]);
    while let Some(state) = queue.pop_front() {
        for &e in &m.by_priority {
            let edge = &m.edges[e as usize];
            if edge.from == state
                && edge.advance != AdvanceMode::Disabled
                && !seen[edge.to as usize]
            {
                seen[edge.to as usize] = true;
                via[edge.to as usize] = Some(e);
                queue.push_back(edge.to);
            }
        }
    }
    if !seen[to as usize] {
        return None;
    }
    let mut path = Vec::new();
    let mut at = to;
    while let Some(e) = via[at as usize] {
        path.push(e);
        at = m.edges[e as usize].from;
    }
    path.reverse();
    Some(path)
}

/// A one-shot stops playing (any pending replay is the caller's to keep or clear).
fn stop_shot(s: &mut NodeState) {
    s.active = false;
    s.fading_out = None;
    s.fade = 0.0;
}

/// The fraction of a requested fade-out still to run after `elapsed` seconds (0: done; a zero
/// fade-out is done at once).
fn fade_left(elapsed: f32, length: f32) -> f32 {
    if length > 0.0 {
        (1.0 - elapsed / length).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Whether transition `e`'s expression held this tick (`advance_expressions` evaluated it).
fn expression_held(results: &[ExpressionResult], e: u32) -> bool {
    results.iter().any(|r| r.transition == e && r.value)
}

/// `x / length` clamped to 0..=1 (1 for no fade).
fn ramp(x: f32, length: f32) -> f32 {
    if length > 0.0 {
        (x / length).clamp(0.0, 1.0)
    } else {
        1.0
    }
}

impl Mix {
    /// The shot (`overlay`) at weight `w` on `out`: blended, or added against the rest pose.
    fn apply(&self, out: &mut Pose, overlay: &Pose, w: f32, mask: Option<&[bool]>) {
        match self {
            Self::Blend => nlerp(out, overlay, w, mask),
            Self::Add { reference } => {
                let added = out.add_offset(overlay, reference, w, mask);
                debug_assert!(added.is_ok(), "poses of one skeleton: {added:?}");
            }
        }
    }
}

/// `out` moved `w` of the way to `to` by nlerp (bones outside `mask` keep `out`'s).
fn nlerp(out: &mut Pose, to: &Pose, w: f32, mask: Option<&[bool]>) {
    let blended = out.nlerp_toward(to, w, mask);
    debug_assert!(blended.is_ok(), "poses of one skeleton: {blended:?}");
}
