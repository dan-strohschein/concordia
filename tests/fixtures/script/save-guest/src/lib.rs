//! The save guest module (`saver`, M21 21.26): the save API from a script, read synchronously.
//! `saver.drive` takes one step a tick on each `saver.Book`: 0 reads slot `slot1` (`before`),
//! writes it and the settings, and reads both straight back; 1 reads the slot again; 2 deletes it
//! and reads it again. `saver.watch`, later in the same tick, notes whether the slot exists
//! (`seen`).

use concordia_reflect::Reflect;
use concordia_script_guest::{
    Module, ModuleDesc, Phase, RunCtx, SaveCache, UserSettings, describe_type, export_module,
    processor,
};
use serde::{Deserialize, Serialize};

/// The slot the module writes.
pub const SLOT: &str = "slot1";

/// What the module saves: the script's own struct, as JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Progress {
    /// Gold.
    pub gold: i64,
    /// Level.
    pub level: u32,
}

/// The saved progress.
pub const SAVED: Progress = Progress { gold: 42, level: 3 };

/// The module's state and what its reads said.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "saver.Book", default)]
pub struct Book {
    /// The next step.
    pub step: u32,
    /// The slot's gold before the first write (-1: not found, -2: not read yet).
    pub before: i64,
    /// The slot's gold at the last read (-1: not found, -2: not read yet).
    pub gold: i64,
    /// The listed slots.
    pub slots: Vec<String>,
    /// The settings' `audio.volume` (-1: not read yet).
    pub volume: f32,
    /// Whether `saver.watch` saw the slot this tick.
    pub seen: bool,
}

impl Default for Book {
    fn default() -> Self {
        Self {
            step: 0,
            before: -2,
            gold: -2,
            slots: Vec::new(),
            volume: -1.0,
            seen: false,
        }
    }
}

/// The module.
pub struct Saver;

impl Module for Saver {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "saver".into(),
            version: 1,
            components: vec![describe_type::<Book>()],
            processors: vec![
                processor("saver.drive", Phase::PrePhysics)
                    .writes::<Book>()
                    .writes::<SaveCache>()
                    .build(),
                processor("saver.watch", Phase::PostPhysics)
                    .reads::<SaveCache>()
                    .writes::<Book>()
                    .build(),
            ],
            ..ModuleDesc::default()
        }
    }

    fn run(name: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        match name {
            "saver.drive" => drive(ctx),
            "saver.watch" => watch(ctx),
            other => Err(format!("unknown processor {other}")),
        }
    }
}

/// The slot's gold, or -1 when it doesn't exist.
fn gold(ctx: &mut RunCtx<'_>) -> Result<i64, String> {
    Ok(ctx
        .load_json_from_slot::<Progress>(SLOT, 0)?
        .map_or(-1, |p| p.gold))
}

fn drive(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let mut books: Vec<Book> = ctx.read()?;
    for book in &mut books {
        match book.step {
            0 => {
                book.before = gold(ctx)?;
                ctx.save_json_to_slot(SLOT, 0, &SAVED)?;
                let mut settings = UserSettings::default();
                settings.set("audio", "volume", serde_json::json!(0.5));
                ctx.save_user_settings(&settings)?;
                book.gold = gold(ctx)?;
                let volume = ctx.load_user_settings()?.get("audio", "volume").cloned();
                book.volume = volume.and_then(|v| v.as_f64()).map_or(-1.0, |v| v as f32);
            }
            1 => book.gold = gold(ctx)?,
            2 => {
                ctx.delete_game_in_slot(SLOT, 0)?;
                book.gold = gold(ctx)?;
            }
            _ => {}
        }
        book.slots = ctx.list_save_games(0)?;
        book.step += 1;
    }
    ctx.write(&books)
}

fn watch(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let mut books: Vec<Book> = ctx.read()?;
    let seen = ctx.does_save_game_exist(SLOT, 0)?;
    for book in &mut books {
        book.seen = seen;
    }
    ctx.write(&books)
}

export_module!(Saver);
