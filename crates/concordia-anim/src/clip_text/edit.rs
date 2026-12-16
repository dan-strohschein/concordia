//! Structured clip edits (M20 20.3, ADR-0421): what `anim.clip_apply` takes. Motion edits change
//! a text clip; notify edits (see [`super::notify`]) also work on imported clips.

use concordia_assets::AssetRef;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::{Clip, Key, LayerChannel};
use crate::curve::{Interp, Tangent};

/// Which keyed channels an edit addresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[allow(non_camel_case_types)]
pub enum KeyGroup {
    /// Control curves (`"<control>.<field>[.<axis>]"`).
    curves,
    /// Additive bone layers (`"<bone>.<part>.<axis>"`).
    layers,
}

/// One edit of a clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum ClipEdit {
    /// Sets header fields (absent fields stay).
    SetHeader {
        /// Frames per second.
        #[serde(default)]
        rate: Option<u32>,
        /// Length in frames.
        #[serde(default)]
        frames: Option<u32>,
        /// Whether it loops.
        #[serde(default)]
        looping: Option<bool>,
        /// The rig its curves key.
        #[serde(default)]
        rig: Option<AssetRef>,
        /// The model the editor previews it on.
        #[serde(default)]
        preview_mesh: Option<AssetRef>,
    },
    /// Sets keys on a channel (created if absent); a key on a keyed frame replaces it.
    SetKeys {
        /// Curves or layers.
        on: KeyGroup,
        /// The channel.
        channel: String,
        /// The keys.
        keys: Vec<Key>,
    },
    /// Deletes the keys on `frames` (each must be keyed); an emptied channel is removed.
    DeleteKeys {
        /// Curves or layers.
        on: KeyGroup,
        /// The channel.
        channel: String,
        /// The keyed frames.
        frames: Vec<u32>,
    },
    /// Moves the keys on `frames` by `by` frames.
    MoveKeys {
        /// Curves or layers.
        on: KeyGroup,
        /// The channel.
        channel: String,
        /// The keyed frames.
        frames: Vec<u32>,
        /// How far (negative: earlier).
        by: i32,
    },
    /// Sets the interpolation and/or tangents of the keys on `frames`.
    SetKeyShape {
        /// Curves or layers.
        on: KeyGroup,
        /// The channel.
        channel: String,
        /// The keyed frames.
        frames: Vec<u32>,
        /// The interpolation after each key.
        #[serde(default)]
        interp: Option<Interp>,
        /// The tangents.
        #[serde(default)]
        tangent: Option<Tangent>,
    },
    /// Adds a notify firing.
    AddEvent {
        /// What happens.
        name: String,
        /// When, in frames (whole frames on text clips).
        frame: f32,
        /// Its notify track (default the first).
        #[serde(default)]
        track: Option<String>,
    },
    /// Moves firing `index` of `name` (in frame order) in time and/or to another track.
    MoveEvent {
        /// The event.
        name: String,
        /// Which firing, from 0.
        index: u32,
        /// The new frame.
        #[serde(default)]
        frame: Option<f32>,
        /// The new track.
        #[serde(default)]
        track: Option<String>,
    },
    /// Removes firing `index` of `name`.
    RemoveEvent {
        /// The event.
        name: String,
        /// Which firing, from 0.
        index: u32,
    },
    /// Renames firing `index` of `name`, or every firing when `index` is absent.
    RenameEvent {
        /// The event.
        name: String,
        /// Which firing (default all).
        #[serde(default)]
        index: Option<u32>,
        /// The new name.
        to: String,
    },
    /// Adds a notify track at `at` (default last).
    AddTrack {
        /// Its name.
        name: String,
        /// Where, from the top.
        #[serde(default)]
        at: Option<u32>,
    },
    /// Removes a notify track and the notifies on it (the last track stays).
    RemoveTrack {
        /// The track.
        name: String,
    },
    /// Renames a notify track.
    RenameTrack {
        /// The track.
        name: String,
        /// The new name.
        to: String,
    },
    /// Bakes the layers of `bones` (default every layer) into their bone tracks and removes them
    /// (Apply Layers): the clip plays the same, with plain tracks.
    ApplyLayers {
        /// The bones.
        #[serde(default)]
        bones: Option<Vec<String>>,
    },
    /// Removes the layers of `bones` (default every layer).
    RemoveLayers {
        /// The bones.
        #[serde(default)]
        bones: Option<Vec<String>>,
    },
}

/// Why an edit was refused: a pointer inside the edit, and what is wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditError {
    /// JSON Pointer relative to the edit (`""`: the edit itself).
    pub pointer: String,
    /// What is wrong.
    pub message: String,
}

impl EditError {
    /// An error at `pointer`.
    pub fn at(pointer: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            pointer: pointer.into(),
            message: message.into(),
        }
    }
}

impl ClipEdit {
    /// Whether it changes motion (refused on imported clips).
    pub fn is_motion(&self) -> bool {
        matches!(
            self,
            Self::SetHeader { .. }
                | Self::SetKeys { .. }
                | Self::DeleteKeys { .. }
                | Self::MoveKeys { .. }
                | Self::SetKeyShape { .. }
                | Self::ApplyLayers { .. }
                | Self::RemoveLayers { .. }
        )
    }

    /// Applies a motion edit to `clip` (false: `self` isn't one).
    pub fn apply_motion(&self, clip: &mut Clip) -> Result<bool, EditError> {
        match self {
            Self::SetHeader {
                rate,
                frames,
                looping,
                rig,
                preview_mesh,
            } => {
                set(&mut clip.rate, *rate);
                set(&mut clip.frames, *frames);
                set(&mut clip.looping, *looping);
                if rig.is_some() {
                    clip.rig.clone_from(rig);
                }
                if preview_mesh.is_some() {
                    clip.preview_mesh.clone_from(preview_mesh);
                }
            }
            Self::SetKeys { on, channel, keys } => {
                let group = group_mut(clip, *on);
                let list = group.entry(channel.clone()).or_default();
                keys.iter().for_each(|k| put_key(list, *k));
            }
            Self::DeleteKeys {
                on,
                channel,
                frames,
            } => {
                let keys = keys_mut(clip, *on, channel)?;
                positions(keys, frames)?;
                keys.retain(|k| !frames.contains(&k.frame));
                if keys.is_empty() {
                    group_mut(clip, *on).remove(channel);
                }
            }
            Self::MoveKeys {
                on,
                channel,
                frames,
                by,
            } => {
                let last = clip.frames;
                move_keys(keys_mut(clip, *on, channel)?, frames, *by, last)?;
            }
            Self::SetKeyShape {
                on,
                channel,
                frames,
                interp,
                tangent,
            } => {
                let keys = keys_mut(clip, *on, channel)?;
                for i in positions(keys, frames)? {
                    set(&mut keys[i].interp, *interp);
                    set(&mut keys[i].tangent, *tangent);
                }
            }
            Self::ApplyLayers { bones } => {
                // Checks the bones first, so a refused edit bakes nothing.
                let mut layered = clip.clone();
                remove_layers(&mut layered, bones.as_deref())?;
                layered.bones = clip.layered_bones(bones.as_deref());
                *clip = layered;
            }
            Self::RemoveLayers { bones } => remove_layers(clip, bones.as_deref())?,
            _ => return Ok(false),
        }
        Ok(true)
    }
}

/// Inserts `key` in frame order, replacing a key on the same frame.
pub fn put_key(keys: &mut Vec<Key>, key: Key) {
    match keys.binary_search_by_key(&key.frame, |k| k.frame) {
        Ok(i) => keys[i] = key,
        Err(i) => keys.insert(i, key),
    }
}

fn set<T>(field: &mut T, value: Option<T>) {
    if let Some(value) = value {
        *field = value;
    }
}

/// `clip`'s channels of group `on`.
pub fn group(clip: &Clip, on: KeyGroup) -> &std::collections::BTreeMap<String, Vec<Key>> {
    match on {
        KeyGroup::curves => &clip.curves,
        KeyGroup::layers => &clip.layers,
    }
}

/// `clip`'s channels of group `on`, to change.
pub fn group_mut(
    clip: &mut Clip,
    on: KeyGroup,
) -> &mut std::collections::BTreeMap<String, Vec<Key>> {
    match on {
        KeyGroup::curves => &mut clip.curves,
        KeyGroup::layers => &mut clip.layers,
    }
}

/// The keys of an existing channel, or an error naming the nearest one.
fn keys_mut<'a>(
    clip: &'a mut Clip,
    on: KeyGroup,
    channel: &str,
) -> Result<&'a mut Vec<Key>, EditError> {
    let group = group_mut(clip, on);
    if !group.contains_key(channel) {
        let nearest =
            concordia_core::suggest::did_you_mean(channel, group.keys().map(String::as_str));
        let hint = nearest
            .first()
            .map(|n| format!("; did you mean {n:?}?"))
            .unwrap_or_default();
        return Err(EditError::at(
            "/channel",
            format!("the clip has no {on:?} channel {channel:?}{hint}"),
        ));
    }
    Ok(group
        .get_mut(channel)
        .unwrap_or_else(|| unreachable!("checked above")))
}

/// The index in `keys` of each of `frames`, each of which must be keyed.
fn positions(keys: &[Key], frames: &[u32]) -> Result<Vec<usize>, EditError> {
    frames
        .iter()
        .enumerate()
        .map(|(j, frame)| {
            keys.iter().position(|k| k.frame == *frame).ok_or_else(|| {
                EditError::at(format!("/frames/{j}"), format!("no key on frame {frame}"))
            })
        })
        .collect()
}

/// Moves the keys on `frames` by `by`, refusing a move past the clip or onto a key that stays.
fn move_keys(keys: &mut Vec<Key>, frames: &[u32], by: i32, last: u32) -> Result<(), EditError> {
    let at = positions(keys, frames)?;
    let moved: Vec<Key> = at
        .iter()
        .map(|i| {
            let to = i64::from(keys[*i].frame) + i64::from(by);
            match (0..=i64::from(last)).contains(&to) {
                true => Ok(Key {
                    frame: to as u32,
                    ..keys[*i]
                }),
                false => Err(EditError::at(
                    "/by",
                    format!(
                        "frame {} moved by {by} is outside the clip (0..={last})",
                        keys[*i].frame
                    ),
                )),
            }
        })
        .collect::<Result<_, _>>()?;
    keys.retain(|k| !frames.contains(&k.frame));
    for key in moved {
        if keys.iter().any(|k| k.frame == key.frame) {
            return Err(EditError::at(
                "/by",
                format!("frame {} already has a key that isn't moving", key.frame),
            ));
        }
        put_key(keys, key);
    }
    Ok(())
}

fn remove_layers(clip: &mut Clip, bones: Option<&[String]>) -> Result<(), EditError> {
    let Some(bones) = bones else {
        clip.layers.clear();
        return Ok(());
    };
    let bone_of = |name: &str| LayerChannel::parse(name).map(|c| c.bone).ok();
    for (j, bone) in bones.iter().enumerate() {
        if !clip
            .layers
            .keys()
            .any(|n| bone_of(n).as_deref() == Some(bone))
        {
            return Err(EditError::at(
                format!("/bones/{j}"),
                format!("bone {bone:?} has no layer"),
            ));
        }
    }
    clip.layers
        .retain(|n, _| !bone_of(n).is_some_and(|b| bones.contains(&b)));
    Ok(())
}
