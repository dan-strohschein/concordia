//! Save games and user settings (M21 21.26, ADR-0445), named after Unreal's `UGameplayStatics`
//! save calls. Reads are synchronous: declare `SaveCache` (`.reads::<SaveCache>()`) and they
//! answer from the play world's saves in the batch, as Unreal's `LoadGameFromSlot` and Godot's
//! `FileAccess` do. Writes and deletes are checked here (errors reach the module's code), change
//! this run's copy at once, and reach the world and the files at the end of the phase.

use concordia_reflect::Reflect;
use concordia_script_protocol::Command;
use concordia_script_protocol::save::{SaveCache, SaveData, SaveOp, UserSettings};
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::{RunCtx, decode};

impl RunCtx<'_> {
    /// Writes `data` to `slot` of `user` (Unreal's `SaveGameToSlot`; atomic: a crash keeps the
    /// old save).
    pub fn save_game_to_slot(
        &mut self,
        slot: &str,
        user: u32,
        data: SaveData,
    ) -> Result<(), String> {
        self.push_save(SaveOp::Write {
            slot: slot.to_owned(),
            user,
            data,
        })
    }

    /// Writes `value` to `slot` as JSON (the module's own struct, serialized by serde).
    pub fn save_json_to_slot<T: Serialize>(
        &mut self,
        slot: &str,
        user: u32,
        value: &T,
    ) -> Result<(), String> {
        self.save_game_to_slot(slot, user, SaveData::json(value)?)
    }

    /// `slot`'s payload, or `None` when it doesn't exist (Unreal's `LoadGameFromSlot`).
    pub fn load_game_from_slot(
        &mut self,
        slot: &str,
        user: u32,
    ) -> Result<Option<SaveData>, String> {
        Ok(self.saves()?.read(user, slot).cloned())
    }

    /// `slot`'s JSON payload read back as `T`, or `None` when it doesn't exist.
    pub fn load_json_from_slot<T: DeserializeOwned>(
        &mut self,
        slot: &str,
        user: u32,
    ) -> Result<Option<T>, String> {
        let saves = self.saves()?;
        saves.read(user, slot).map(SaveData::read_json).transpose()
    }

    /// Whether `slot` exists (Unreal's `DoesSaveGameExist`).
    pub fn does_save_game_exist(&mut self, slot: &str, user: u32) -> Result<bool, String> {
        Ok(self.saves()?.exists(user, slot))
    }

    /// `user`'s slot names, sorted.
    pub fn list_save_games(&mut self, user: u32) -> Result<Vec<String>, String> {
        Ok(self.saves()?.list(user))
    }

    /// Deletes `slot` (Unreal's `DeleteGameInSlot`; a missing slot is not an error).
    pub fn delete_game_in_slot(&mut self, slot: &str, user: u32) -> Result<(), String> {
        self.push_save(SaveOp::Delete {
            slot: slot.to_owned(),
            user,
        })
    }

    /// The player's settings (defaults when none were saved; `UGameUserSettings::LoadSettings`).
    pub fn load_user_settings(&mut self) -> Result<UserSettings, String> {
        Ok(self.saves()?.settings.clone())
    }

    /// Writes the player's settings (`UGameUserSettings::SaveSettings`).
    pub fn save_user_settings(&mut self, settings: &UserSettings) -> Result<(), String> {
        self.push_save(SaveOp::WriteSettings(Box::new(settings.clone())))
    }

    /// This run's copy of the saves: the batch's, with this run's writes applied.
    fn saves(&mut self) -> Result<&mut SaveCache, String> {
        if self.saves.is_none() {
            let info = SaveCache::type_info();
            let column = self.batch.column(info.name).ok_or_else(|| {
                format!(
                    "{} is not in this batch; declare it to read saves",
                    info.name
                )
            })?;
            let cache = decode::<SaveCache>(info, 1, &column.data)?.pop();
            self.saves = Some(cache.ok_or("the save cache column is empty")?);
        }
        self.saves
            .as_mut()
            .ok_or_else(|| "no save cache".to_owned())
    }

    fn push_save(&mut self, op: SaveOp) -> Result<(), String> {
        op.check()?;
        if self.batch.column(SaveCache::type_info().name).is_some() {
            self.saves()?.apply(&op)?;
        }
        self.out.commands.push(Command::Save(op));
        Ok(())
    }
}
