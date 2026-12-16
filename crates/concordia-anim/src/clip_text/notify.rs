//! Notifies as the Sequence editor edits them (M20 20.3, ADR-0421): named tracks and every event
//! firing placed on one. A text clip's events and an imported clip's `clip_events` both convert
//! to and from this one list, so every notify edit has a single implementation.

use std::collections::BTreeMap;

use concordia_assets::{ClipEvent, NotifyLayout};

use super::Clip;
use super::edit::{ClipEdit, EditError};

/// The track a clip without notify tracks places everything on (Unreal's default name).
pub const FIRST_TRACK: &str = "1";

/// One event firing.
#[derive(Debug, Clone, PartialEq)]
pub struct Firing {
    /// What happens.
    pub name: String,
    /// When, in frames.
    pub frame: f32,
    /// The notify track it sits on.
    pub track: String,
    /// Its imported time in seconds, kept exact until it moves.
    pub seconds: Option<f32>,
}

/// A clip's notify tracks and firings.
#[derive(Debug, Clone, PartialEq)]
pub struct Notifies {
    /// Track names, top to bottom (never empty).
    pub tracks: Vec<String>,
    /// Every firing, in frame order.
    pub firings: Vec<Firing>,
}

impl Notifies {
    /// A text clip's notifies.
    pub fn of_text(clip: &Clip) -> Self {
        let tracks = tracks_of(&clip.notifies);
        let mut firings = Vec::new();
        for (name, frames) in &clip.events {
            let placed = clip.notifies.placed.get(name);
            for (i, frame) in frames.iter().enumerate() {
                firings.push(Firing {
                    name: name.clone(),
                    frame: *frame as f32,
                    track: track_at(placed, i, &tracks),
                    seconds: None,
                });
            }
        }
        Self::sorted(tracks, firings)
    }

    /// An imported clip's notifies: its events (seconds) at `rate` frames per second.
    pub fn of_imported(events: &[ClipEvent], layout: &NotifyLayout, rate: f32) -> Self {
        let tracks = tracks_of(layout);
        let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
        let mut sorted: Vec<&ClipEvent> = events.iter().collect();
        sorted.sort_by(|a, b| a.time.total_cmp(&b.time));
        let firings = sorted
            .into_iter()
            .map(|e| {
                let i = seen.entry(e.name.as_str()).or_default();
                let track = track_at(layout.placed.get(&e.name), *i, &tracks);
                *i += 1;
                Firing {
                    name: e.name.clone(),
                    frame: e.time * rate,
                    track,
                    seconds: Some(e.time),
                }
            })
            .collect();
        Self::sorted(tracks, firings)
    }

    /// Writes them into a text clip's events and layout; frames must be whole.
    pub fn into_text(self, clip: &mut Clip) -> Result<(), EditError> {
        let mut events: BTreeMap<String, Vec<u32>> = BTreeMap::new();
        for f in &self.firings {
            if f.frame.fract() != 0.0 || f.frame < 0.0 {
                return Err(EditError::at(
                    "/frame",
                    format!("a text clip fires events on whole frames, not {}", f.frame),
                ));
            }
            events
                .entry(f.name.clone())
                .or_default()
                .push(f.frame as u32);
        }
        clip.notifies = self.layout();
        clip.events = events;
        Ok(())
    }

    /// Its events in seconds at `rate`, and its layout, for an imported clip's settings.
    pub fn into_imported(self, rate: f32) -> (Vec<ClipEvent>, NotifyLayout) {
        let layout = self.layout();
        let events = self
            .firings
            .into_iter()
            .map(|f| ClipEvent {
                time: f.seconds.unwrap_or(f.frame / rate),
                name: f.name,
            })
            .collect();
        (events, layout)
    }

    /// Applies a notify edit (false: `edit` isn't one) on a clip `last` frames long.
    pub fn apply(&mut self, edit: &ClipEdit, last: f32) -> Result<bool, EditError> {
        match edit {
            ClipEdit::AddEvent { name, frame, track } => {
                check_name(name, "/name")?;
                check_frame(*frame, last, "/frame")?;
                let track = self.track_or_first(track.as_deref(), "/track")?;
                self.firings.push(Firing {
                    name: name.clone(),
                    frame: *frame,
                    track,
                    seconds: None,
                });
            }
            ClipEdit::MoveEvent {
                name,
                index,
                frame,
                track,
            } => {
                let at = self.firing(name, *index)?;
                if let Some(frame) = frame {
                    check_frame(*frame, last, "/frame")?;
                    self.firings[at].frame = *frame;
                    self.firings[at].seconds = None;
                }
                if let Some(track) = track {
                    self.firings[at].track = self.track_or_first(Some(track), "/track")?;
                }
            }
            ClipEdit::RemoveEvent { name, index } => {
                let at = self.firing(name, *index)?;
                self.firings.remove(at);
            }
            ClipEdit::RenameEvent { name, index, to } => self.rename_event(name, *index, to)?,
            ClipEdit::AddTrack { name, at } => self.add_track(name, *at)?,
            ClipEdit::RemoveTrack { name } => self.remove_track(name)?,
            ClipEdit::RenameTrack { name, to } => self.rename_track(name, to)?,
            _ => return Ok(false),
        }
        self.firings.sort_by(|a, b| a.frame.total_cmp(&b.frame));
        Ok(true)
    }

    fn sorted(tracks: Vec<String>, mut firings: Vec<Firing>) -> Self {
        firings.sort_by(|a, b| a.frame.total_cmp(&b.frame));
        Self { tracks, firings }
    }

    /// The layout to store: empty when everything is on the lone default track.
    fn layout(&self) -> NotifyLayout {
        let first = &self.tracks[0];
        if self.tracks.len() == 1 && first == FIRST_TRACK {
            return NotifyLayout::default();
        }
        let mut placed: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for f in &self.firings {
            placed
                .entry(f.name.clone())
                .or_default()
                .push(f.track.clone());
        }
        placed.retain(|_, tracks| tracks.iter().any(|t| t != first));
        NotifyLayout {
            tracks: self.tracks.clone(),
            placed,
        }
    }

    /// The position of `name`'s `index`th firing (in frame order).
    fn firing(&self, name: &str, index: u32) -> Result<usize, EditError> {
        let of_name: Vec<usize> = (0..self.firings.len())
            .filter(|i| self.firings[*i].name == name)
            .collect();
        match (of_name.is_empty(), of_name.get(index as usize)) {
            (true, _) => Err(EditError::at(
                "/name",
                format!("the clip has no event {name:?}"),
            )),
            (false, None) => Err(EditError::at(
                "/index",
                format!(
                    "event {name:?} fires {} times; no firing {index}",
                    of_name.len()
                ),
            )),
            (false, Some(at)) => Ok(*at),
        }
    }

    fn track_or_first(&self, track: Option<&str>, pointer: &str) -> Result<String, EditError> {
        match track {
            None => Ok(self.tracks[0].clone()),
            Some(t) if self.tracks.iter().any(|x| x == t) => Ok(t.to_owned()),
            Some(t) => Err(EditError::at(
                pointer,
                format!("there is no notify track {t:?} (tracks: {:?})", self.tracks),
            )),
        }
    }

    fn rename_event(&mut self, name: &str, index: Option<u32>, to: &str) -> Result<(), EditError> {
        check_name(to, "/to")?;
        match index {
            Some(index) => {
                let at = self.firing(name, index)?;
                self.firings[at].name = to.to_owned();
            }
            None => {
                self.firing(name, 0)?;
                self.firings
                    .iter_mut()
                    .filter(|f| f.name == name)
                    .for_each(|f| f.name = to.to_owned());
            }
        }
        Ok(())
    }

    fn add_track(&mut self, name: &str, at: Option<u32>) -> Result<(), EditError> {
        self.free_track_name(name, "/name")?;
        let at = at.map_or(self.tracks.len(), |a| a as usize);
        if at > self.tracks.len() {
            return Err(EditError::at(
                "/at",
                format!(
                    "there are {} tracks; insert at 0..={}",
                    self.tracks.len(),
                    self.tracks.len()
                ),
            ));
        }
        self.tracks.insert(at, name.to_owned());
        Ok(())
    }

    /// Removes track `name` and the notifies on it; the last track stays.
    fn remove_track(&mut self, name: &str) -> Result<(), EditError> {
        self.track_or_first(Some(name), "/name")?;
        if self.tracks.len() == 1 {
            return Err(EditError::at(
                "/name",
                "a clip keeps at least one notify track",
            ));
        }
        self.tracks.retain(|t| t != name);
        self.firings.retain(|f| f.track != name);
        Ok(())
    }

    fn rename_track(&mut self, name: &str, to: &str) -> Result<(), EditError> {
        self.track_or_first(Some(name), "/name")?;
        if name == to {
            return Ok(());
        }
        self.free_track_name(to, "/to")?;
        for t in self.tracks.iter_mut().filter(|t| *t == name) {
            *t = to.to_owned();
        }
        for f in self.firings.iter_mut().filter(|f| f.track == name) {
            f.track = to.to_owned();
        }
        Ok(())
    }

    fn free_track_name(&self, name: &str, pointer: &str) -> Result<(), EditError> {
        check_name(name, pointer)?;
        match self.tracks.iter().any(|t| t == name) {
            true => Err(EditError::at(
                pointer,
                format!("there is already a notify track {name:?}"),
            )),
            false => Ok(()),
        }
    }
}

fn tracks_of(layout: &NotifyLayout) -> Vec<String> {
    match layout.tracks.is_empty() {
        true => vec![FIRST_TRACK.to_owned()],
        false => layout.tracks.clone(),
    }
}

/// Firing `i`'s placed track, or the first when unplaced.
fn track_at(placed: Option<&Vec<String>>, i: usize, tracks: &[String]) -> String {
    placed
        .and_then(|p| p.get(i))
        .filter(|t| tracks.contains(t))
        .unwrap_or(&tracks[0])
        .clone()
}

fn check_name(name: &str, pointer: &str) -> Result<(), EditError> {
    match name.trim().is_empty() {
        true => Err(EditError::at(pointer, "a name can't be empty")),
        false => Ok(()),
    }
}

fn check_frame(frame: f32, last: f32, pointer: &str) -> Result<(), EditError> {
    match frame.is_finite() && (0.0..=last).contains(&frame) {
        true => Ok(()),
        false => Err(EditError::at(
            pointer,
            format!("frame {frame} is outside the clip (0..={last})"),
        )),
    }
}
