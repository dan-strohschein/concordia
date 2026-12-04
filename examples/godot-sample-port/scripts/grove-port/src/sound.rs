//! `AudioStreamPlayer3D.play()` for translated scripts: a [`Play`] to an emitter turns its
//! `playing` on, which sounds its one-shot cue. The engine starts a cue when `playing` turns
//! true, so a [`Play::from_start`] to an emitter already playing turns it off this tick and
//! raises the `Play` again for the next, restarting the cue (one tick late) as Godot's `play()`
//! restarts the stream.

use concordia_reflect::Reflect;
use concordia_script_guest::RunCtx;
use serde::{Deserialize, Serialize};

use crate::engine::AudioEmitter;

/// Signal (to an `AudioEmitter` entity): play its cue.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "grove.Play", default)]
pub struct Play {
    /// Restart a cue that is already playing (Godot's `play()` always does).
    pub from_start: bool,
}

/// What `play` does to `emitter`: the `Play` to raise again next tick, if it restarts.
pub fn respond(emitter: &mut AudioEmitter, play: Play) -> Option<Play> {
    match (emitter.playing, play.from_start) {
        (false, _) => {
            emitter.playing = true;
            None
        }
        (true, true) => {
            emitter.playing = false;
            Some(play)
        }
        (true, false) => None,
    }
}

/// `grove.sound`: responds to the `Play`s delivered to each emitter (several in one tick are
/// one, restarting if any asks to).
pub(crate) fn run(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let plays = ctx.signals::<Play>()?;
    if plays.is_empty() {
        return Ok(());
    }
    let ids = ctx.ids().to_vec();
    let mut emitters: Vec<AudioEmitter> = ctx.read()?;
    for (row, id) in ids.iter().enumerate() {
        let mut to_me = plays.iter().filter(|(target, _)| target == id).peekable();
        if to_me.peek().is_none() {
            continue;
        }
        let play = Play {
            from_start: to_me.any(|(_, p)| p.from_start),
        };
        if let Some(again) = respond(&mut emitters[row], play) {
            ctx.signal(*id, &again)?;
        }
    }
    ctx.write(&emitters)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RESTART: Play = Play { from_start: true };

    #[test]
    fn a_play_starts_an_idle_emitter() {
        let mut emitter = AudioEmitter::default();
        assert_eq!(respond(&mut emitter, RESTART), None);
        assert!(emitter.playing);
    }

    #[test]
    fn a_repeat_play_restarts_the_cue_on_the_next_tick() {
        let mut emitter = AudioEmitter {
            playing: true,
            ..AudioEmitter::default()
        };
        let again = respond(&mut emitter, RESTART);
        assert!(
            !emitter.playing,
            "off this tick, so the engine stops the voice"
        );
        assert_eq!(
            again,
            Some(RESTART),
            "and on again next tick, starting it anew"
        );
        assert_eq!(respond(&mut emitter, RESTART), None);
        assert!(emitter.playing);
    }

    #[test]
    fn a_play_not_from_the_start_leaves_a_playing_cue_alone() {
        let mut emitter = AudioEmitter {
            playing: true,
            ..AudioEmitter::default()
        };
        assert_eq!(respond(&mut emitter, Play { from_start: false }), None);
        assert!(emitter.playing);
    }
}
