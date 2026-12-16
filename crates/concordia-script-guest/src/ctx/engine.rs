//! Engine-wide state a run reads and changes (M21 21.33): the clocks and global time dilation
//! (Unreal's `GetTimeSeconds` / `GetUnpausedTimeSeconds` / `GetRealTimeSeconds` and
//! `SetGlobalTimeDilation`; Godot's `Time.get_ticks_msec` and `Engine.time_scale`), log severity
//! (`UE_LOG` verbosity; `push_error`, `push_warning`), applied user settings
//! (`UGameUserSettings::ApplySettings`) and run-time input-map edits (Enhanced Input mapping
//! contexts and player-mapped keys; Godot's `InputMap`).

use concordia_script_protocol::input_map::{InputMapEdit, InputMapOp};
use concordia_script_protocol::log::{self, LogLevel};
use concordia_script_protocol::save::UserSettings;
use concordia_script_protocol::{Command, GameClock, Target};

use super::RunCtx;

impl RunCtx<'_> {
    /// The clocks as the tick began. A backend without world queries (native) has only the
    /// tick context: game and real time read as its unpaused time, dilation as 1.
    pub fn clock(&self) -> GameClock {
        self.world.clock().unwrap_or(GameClock {
            game_time: self.tick.time,
            unpaused_time: self.tick.time,
            real_time: self.tick.time,
            real_dt: self.tick.dt,
            time_dilation: 1.0,
        })
    }

    /// Dilated seconds of unpaused play (Unreal's `GetTimeSeconds`).
    pub fn game_time_seconds(&self) -> f64 {
        self.clock().game_time
    }

    /// Dilated seconds of play, paused ticks included (`GetUnpausedTimeSeconds`).
    pub fn unpaused_time_seconds(&self) -> f64 {
        self.clock().unpaused_time
    }

    /// Unscaled seconds of play, paused ticks included (`GetRealTimeSeconds`): the fixed steps
    /// summed, so a replay reads the same.
    pub fn real_time_seconds(&self) -> f64 {
        self.clock().real_time
    }

    /// Unscaled seconds this tick (the undilated delta).
    pub fn real_dt(&self) -> f32 {
        self.clock().real_dt
    }

    /// Real time in whole milliseconds (Godot's `Time.get_ticks_msec`).
    pub fn ticks_msec(&self) -> u64 {
        self.clock().ticks_msec()
    }

    /// Real time in whole microseconds (Godot's `Time.get_ticks_usec`).
    pub fn ticks_usec(&self) -> u64 {
        self.clock().ticks_usec()
    }

    /// The global time dilation (Unreal's `GetGlobalTimeDilation`, Godot's `Engine.time_scale`).
    pub fn time_dilation(&self) -> f32 {
        self.clock().time_dilation
    }

    /// Sets the global time dilation from the next tick (`SetGlobalTimeDilation`); clamped to
    /// 0..=20 as Unreal clamps it, NaN refused.
    pub fn set_time_dilation(&mut self, dilation: f32) -> Result<(), String> {
        if dilation.is_nan() {
            return Err("time dilation is not a number".into());
        }
        self.out.commands.push(Command::SetTimeDilation(dilation));
        Ok(())
    }

    /// Logs a line at `level`, attributed to the module.
    pub fn log_at(&mut self, level: LogLevel, message: &str) {
        (self.log)(&log::encode(level, message));
    }

    /// Logs an error (`UE_LOG` `Error`, Godot's `push_error`): an oracle suite fails on one.
    pub fn error(&mut self, message: &str) {
        self.log_at(LogLevel::Error, message);
    }

    /// Logs a warning (`UE_LOG` `Warning`, Godot's `push_warning`).
    pub fn warning(&mut self, message: &str) {
        self.log_at(LogLevel::Warning, message);
    }

    /// Puts `settings` into effect at the end of the phase and saves them
    /// (`UGameUserSettings::ApplySettings`). Saving needs nothing declared; a processor that
    /// declared `SaveCache` sees the write at once.
    pub fn apply_user_settings(&mut self, settings: &UserSettings) -> Result<(), String> {
        self.apply_user_settings_unsaved(settings)?;
        self.save_user_settings(settings)
    }

    /// Puts `settings` into effect at the end of the phase without saving them
    /// (`ApplyNonResolutionSettings` and `ApplyResolutionSettings`; Godot's `Engine.max_fps`).
    pub fn apply_user_settings_unsaved(&mut self, settings: &UserSettings) -> Result<(), String> {
        settings.check()?;
        let command = Command::ApplySettings(Box::new(settings.clone()));
        self.out.commands.push(command);
        Ok(())
    }

    /// Edits the play world's input map from the next tick (raised on `target`, any entity).
    pub fn edit_input_map(
        &mut self,
        target: impl Into<Target>,
        op: InputMapOp,
    ) -> Result<(), String> {
        self.signal(target, &InputMapEdit { op })
    }
}
