//! A graph clip node's playing window (M21 21.105, ADR-0540): the whole clip, or a custom
//! timeline set at run time (Godot's `AnimationNodeAnimation` custom timeline with
//! `stretch_time_scale` off; Unreal's sequence player start position and a montage section's
//! length). The node's time runs over the window; the clip is sampled at `start` plus it.

use concordia_assets::ClipEvent;

use crate::events::{Crossing, crossed_events, crossed_times};
use crate::graph_player::ClipTimeline;

/// Where a clip node plays: node time `0..length` samples clip time `start..start + length`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Window {
    start: f32,
    length: f32,
    looping: bool,
    /// The clip's own length.
    duration: f32,
    /// A custom timeline (otherwise the whole clip, node time = clip time).
    custom: bool,
}

impl Window {
    /// The whole clip of `duration` seconds, looping or not (the node as authored).
    pub(crate) fn whole(duration: f32, looping: bool) -> Self {
        Self {
            start: 0.0,
            length: duration,
            looping,
            duration,
            custom: false,
        }
    }

    /// `timeline` over a clip of `duration` seconds; an invalid timeline (refused by
    /// [`ClipTimeline::check`]) or a clip without length plays the whole clip.
    pub(crate) fn new(timeline: Option<&ClipTimeline>, duration: f32, looping: bool) -> Self {
        match timeline {
            Some(t) if t.check().is_ok() && duration > 0.0 => Self {
                start: t.start,
                length: t.length,
                looping: t.looping,
                duration,
                custom: true,
            },
            _ => Self::whole(duration, looping),
        }
    }

    /// The window's length in seconds (the node's cycle).
    pub(crate) fn length(&self) -> f32 {
        self.length
    }

    /// Whether the node wraps at the window's end.
    pub(crate) fn looping(&self) -> bool {
        self.looping
    }

    /// Whether this is a custom timeline (restarts begin at its start).
    pub(crate) fn is_custom(&self) -> bool {
        self.custom
    }

    /// The clip time sampled at node time `time`: past the clip's end it wraps when the window
    /// loops and holds the clip's last pose otherwise.
    pub(crate) fn clip_time(&self, time: f32) -> f32 {
        if !self.custom {
            return time;
        }
        let t = self.start + time;
        match (t > self.duration, self.looping) {
            (false, _) => t,
            (true, true) => t.rem_euclid(self.duration),
            (true, false) => self.duration,
        }
    }

    /// The clip `events` a step of `delta` from node time `time` crosses (indices into
    /// `events`): only those inside the window, once per lap of the window when it loops.
    pub(crate) fn crossed(&self, events: &[ClipEvent], time: f32, delta: f32) -> Vec<Crossing> {
        if !self.custom {
            return crossed_events(events, self.duration, self.looping, time, delta);
        }
        let (times, index) = self.window_events(events);
        crossed_times(&times, self.length, self.looping, time, delta)
            .into_iter()
            .map(|c| Crossing {
                event: index[c.event],
                at: c.at,
            })
            .collect()
    }

    /// The window times of `events` (an event in a looping window past the clip's end recurs
    /// once per clip lap) with each one's event index.
    fn window_events(&self, events: &[ClipEvent]) -> (Vec<f32>, Vec<usize>) {
        let laps = match self.looping {
            true => ((self.start + self.length) / self.duration).ceil() as u32,
            false => 1,
        };
        let mut times = Vec::new();
        let mut index = Vec::new();
        for lap in 0..laps.min(10_000) {
            for (i, e) in events.iter().enumerate() {
                let w = e.time + lap as f32 * self.duration - self.start;
                let inside = match self.looping {
                    true => (0.0..self.length).contains(&w),
                    false => (0.0..=self.length).contains(&w),
                };
                if inside {
                    times.push(w);
                    index.push(i);
                }
            }
        }
        (times, index)
    }
}
