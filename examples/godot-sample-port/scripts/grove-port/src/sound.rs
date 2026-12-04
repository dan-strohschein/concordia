//! `AudioStreamPlayer3D.play()` for translated scripts: a [`Play`] to an emitter turns its
//! `playing` on, which sounds its one-shot cue once.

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

/// `grove.sound`: sets `playing` on each emitter a `Play` was delivered to.
pub(crate) fn run(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let plays = ctx.signals::<Play>()?;
    if plays.is_empty() {
        return Ok(());
    }
    let ids = ctx.ids().to_vec();
    let mut emitters: Vec<AudioEmitter> = ctx.read()?;
    for (target, _) in &plays {
        if let Some(row) = ids.iter().position(|id| id == target) {
            emitters[row].playing = true;
        }
    }
    ctx.write(&emitters)
}
