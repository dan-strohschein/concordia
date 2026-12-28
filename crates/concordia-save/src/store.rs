//! Slots and settings in a [`UserFolder`]: every write goes to a temp file beside the target and
//! is renamed over it, so a crash leaves the old file whole.

use std::path::{Path, PathBuf};

use concordia_core::fs::{Visibility, write_atomically};
use concordia_script_protocol::save::{SaveCache, SaveData, SaveOp, UserSettings, check_slot};

use crate::document::{decode_save, encode_save};
use crate::{SaveError, UserFolder};

/// A slot file's extension (`<slot>.sav.ron`).
pub const SLOT_EXTENSION: &str = ".sav.ron";
/// The settings file in the user folder.
pub const SETTINGS_FILE: &str = "settings.ron";

/// The save slots and settings of one user folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveStore {
    folder: UserFolder,
}

impl SaveStore {
    /// The store in `folder` (created on the first write).
    pub fn new(folder: UserFolder) -> Self {
        Self { folder }
    }

    /// Its folder.
    pub fn folder(&self) -> &UserFolder {
        &self.folder
    }

    /// The file `slot` of `user` lives in (the name is checked).
    pub fn slot_path(&self, user: u32, slot: &str) -> Result<PathBuf, SaveError> {
        check_slot(slot).map_err(SaveError::Invalid)?;
        Ok(self
            .folder
            .saves(user)
            .join(format!("{slot}{SLOT_EXTENSION}")))
    }

    /// Writes `data` to `slot` of `user`, atomically (Unreal's `SaveGameToSlot`).
    pub fn write(&self, user: u32, slot: &str, data: &SaveData) -> Result<(), SaveError> {
        let path = self.slot_path(user, slot)?;
        let text =
            encode_save(data).map_err(|m| SaveError::Invalid(format!("slot {slot}: {m}")))?;
        write_atomically(&path, text.as_bytes(), Visibility::Default)
            .map_err(|e| SaveError::io(&path, e))
    }

    /// Carries out a save command (a write, a delete, a settings write or a report), as scripts'
    /// commands and the Engine API's `save.*` and `settings.set` do.
    pub fn apply(&self, op: &SaveOp) -> Result<(), SaveError> {
        match op {
            SaveOp::Write { slot, user, data } => self.write(*user, slot, data),
            SaveOp::Delete { slot, user } => self.delete(*user, slot).map(drop),
            SaveOp::WriteSettings(settings) => self.write_settings(settings),
            SaveOp::Report(report) => self.apply_report(report),
        }
    }

    /// `slot` of `user`, or `None` when it doesn't exist (`LoadGameFromSlot`).
    pub fn read(&self, user: u32, slot: &str) -> Result<Option<SaveData>, SaveError> {
        let path = self.slot_path(user, slot)?;
        let Some(text) = read_if_exists(&path)? else {
            return Ok(None);
        };
        decode_save(&text)
            .map(Some)
            .map_err(|message| SaveError::Corrupt { path, message })
    }

    /// Whether `slot` of `user` exists (`DoesSaveGameExist`).
    pub fn exists(&self, user: u32, slot: &str) -> Result<bool, SaveError> {
        Ok(self.slot_path(user, slot)?.is_file())
    }

    /// Deletes `slot` of `user`; returns whether it existed (`DeleteGameInSlot`).
    pub fn delete(&self, user: u32, slot: &str) -> Result<bool, SaveError> {
        let path = self.slot_path(user, slot)?;
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(SaveError::io(&path, e)),
        }
    }

    /// `user`'s slots, sorted (temp files and foreign files are skipped).
    pub fn list(&self, user: u32) -> Result<Vec<String>, SaveError> {
        let dir = self.folder.saves(user);
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(SaveError::io(&dir, e)),
        };
        let mut slots = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| SaveError::io(&dir, e))?;
            if let Some(slot) = slot_of(&entry.path()) {
                slots.push(slot);
            }
        }
        slots.sort();
        Ok(slots)
    }

    /// The users with a save folder, sorted (folders not named by a number are skipped).
    pub fn users(&self) -> Result<Vec<u32>, SaveError> {
        let dir = self.folder.root().join("saves");
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(SaveError::io(&dir, e)),
        };
        let mut users = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| SaveError::io(&dir, e))?;
            let user = entry
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<u32>().ok());
            if let Some(user) = user.filter(|_| entry.path().is_dir()) {
                users.push(user);
            }
        }
        users.sort_unstable();
        Ok(users)
    }

    /// Every user's slots and the settings, for a play world's cache. What can't be read is
    /// left out (a bad settings file reads as the defaults) and returned as problems.
    pub fn snapshot(&self) -> (SaveCache, Vec<SaveError>) {
        let mut cache = SaveCache::default();
        let mut problems = Vec::new();
        let users = self.users().unwrap_or_else(|e| {
            problems.push(e);
            Vec::new()
        });
        for user in users {
            let slots = self.list(user).unwrap_or_else(|e| {
                problems.push(e);
                Vec::new()
            });
            for slot in slots {
                match self.read(user, &slot) {
                    Ok(Some(data)) => cache.insert(user, &slot, data),
                    Ok(None) => {}
                    Err(e) => problems.push(e),
                }
            }
        }
        match self.read_settings() {
            Ok(settings) => cache.settings = settings,
            Err(e) => problems.push(e),
        }
        match self.files() {
            Ok(files) => cache.files = files,
            Err(e) => problems.push(e),
        }
        (cache, problems)
    }

    /// The settings file.
    pub fn settings_path(&self) -> PathBuf {
        self.folder.root().join(SETTINGS_FILE)
    }

    /// The player's settings: defaults when there is no file (fields the file leaves out take
    /// their defaults too); a file that doesn't read or check is an error.
    pub fn read_settings(&self) -> Result<UserSettings, SaveError> {
        Ok(self.saved_settings()?.unwrap_or_default())
    }

    /// The player's settings as [`SaveStore::read_settings`], or `None` when there is no file.
    pub fn saved_settings(&self) -> Result<Option<UserSettings>, SaveError> {
        let path = self.settings_path();
        let Some(text) = read_if_exists(&path)? else {
            return Ok(None);
        };
        let corrupt = |message: String| SaveError::Corrupt {
            path: path.clone(),
            message,
        };
        let settings: UserSettings =
            concordia_scene::read_document(&text).map_err(|e| corrupt(e.to_string()))?;
        settings.check().map_err(corrupt)?;
        Ok(Some(settings))
    }

    /// Writes the player's settings, atomically, as canonical RON (checked first).
    pub fn write_settings(&self, settings: &UserSettings) -> Result<(), SaveError> {
        settings
            .check()
            .map_err(|m| SaveError::Invalid(format!("settings: {m}")))?;
        let text = concordia_scene::write_document(settings)
            .map_err(|e| SaveError::Invalid(format!("settings: {e}")))?;
        let path = self.settings_path();
        write_atomically(&path, text.as_bytes(), Visibility::Default)
            .map_err(|e| SaveError::io(&path, e))
    }
}

/// A file's text, or `None` when it doesn't exist.
fn read_if_exists(path: &Path) -> Result<Option<String>, SaveError> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(SaveError::io(path, e)),
    }
}

/// The slot a file holds, if it is a slot file with a valid name.
fn slot_of(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    let slot = name.strip_suffix(SLOT_EXTENSION)?;
    check_slot(slot).is_ok().then(|| slot.to_owned())
}
