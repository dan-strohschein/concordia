//! Save games and user settings (M21 21.26, ADR-0445): Unreal's `SaveGameToSlot` family and
//! `UGameUserSettings`. Reads are synchronous: a processor that declares [`SaveCache`] gets the
//! play world's saves in its batch and reads them in place (`LoadGameFromSlot`,
//! `DoesSaveGameExist`). Writes and deletes are [`SaveOp`] commands: they change the run's copy at
//! once, the world's cache by the end of the phase, and the files atomically.
//! [`SaveOp::check`] is the structural check the guest SDK and the host both run.

use std::collections::BTreeMap;

use concordia_reflect::Reflect;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// The longest slot name.
pub const MAX_SLOT_LEN: usize = 64;
/// The largest save payload a script may write (16 MiB).
pub const MAX_SAVE_BYTES: usize = 16 << 20;
/// The current [`UserSettings::version`].
pub const SETTINGS_VERSION: u32 = 1;
/// The highest overall quality level (Unreal's scalability: 0 low to 3 epic, 4 cinematic).
pub const MAX_QUALITY: u8 = 4;

/// How a save's bytes are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "SaveFormat")]
pub enum SaveFormat {
    /// JSON text (the SDK's typed helpers, Godot's `JSON.stringify`).
    #[default]
    Json,
    /// RON text.
    Ron,
    /// Any other UTF-8 text.
    Text,
    /// Opaque bytes.
    Bytes,
}

impl SaveFormat {
    /// Whether the payload must be UTF-8 text.
    pub fn is_text(self) -> bool {
        !matches!(self, Self::Bytes)
    }
}

/// A save's payload: the script's own serialization, stored as is.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "SaveData", default)]
pub struct SaveData {
    /// How `bytes` are written.
    pub format: SaveFormat,
    /// The payload.
    pub bytes: Vec<u8>,
}

impl SaveData {
    /// `value` as JSON.
    pub fn json<T: Serialize>(value: &T) -> Result<Self, String> {
        let bytes = serde_json::to_vec(value).map_err(|e| format!("save data: {e}"))?;
        Ok(Self {
            format: SaveFormat::Json,
            bytes,
        })
    }

    /// Text in `format` (not [`SaveFormat::Bytes`]).
    pub fn text(format: SaveFormat, text: impl Into<String>) -> Self {
        debug_assert!(format.is_text());
        Self {
            format,
            bytes: text.into().into_bytes(),
        }
    }

    /// Opaque bytes.
    pub fn bytes(bytes: Vec<u8>) -> Self {
        Self {
            format: SaveFormat::Bytes,
            bytes,
        }
    }

    /// The payload as text, if it is a text format and UTF-8.
    pub fn as_text(&self) -> Option<&str> {
        self.format
            .is_text()
            .then(|| std::str::from_utf8(&self.bytes).ok())
            .flatten()
    }

    /// A JSON payload read back as `T`.
    pub fn read_json<T: DeserializeOwned>(&self) -> Result<T, String> {
        if self.format != SaveFormat::Json {
            return Err(format!("save data is {:?}, not JSON", self.format));
        }
        serde_json::from_slice(&self.bytes).map_err(|e| format!("save data: {e}"))
    }

    /// Checks the size, that text is UTF-8 and that JSON parses.
    pub fn check(&self) -> Result<(), String> {
        if self.bytes.len() > MAX_SAVE_BYTES {
            return Err(format!(
                "save data: {} bytes, more than the {MAX_SAVE_BYTES} allowed",
                self.bytes.len()
            ));
        }
        if self.format.is_text() && std::str::from_utf8(&self.bytes).is_err() {
            return Err(format!("save data: {:?} text is not UTF-8", self.format));
        }
        if self.format == SaveFormat::Json {
            serde_json::from_slice::<serde_json::Value>(&self.bytes)
                .map_err(|e| format!("save data: not JSON: {e}"))?;
        }
        Ok(())
    }
}

/// Checks a slot name: 1 to [`MAX_SLOT_LEN`] of `A-Z a-z 0-9 _ - .`, not starting with a dot, so
/// a slot is always one file inside the save folder.
pub fn check_slot(slot: &str) -> Result<(), String> {
    check_name("slot", slot)
}

/// Checks that `name` (a `what`: a slot, a game id) is a safe single file or folder name: 1 to
/// [`MAX_SLOT_LEN`] of `A-Z a-z 0-9 _ - .`, not starting with a dot.
pub fn check_name(what: &str, name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > MAX_SLOT_LEN {
        return Err(format!(
            "{what} {name:?}: needs 1 to {MAX_SLOT_LEN} characters"
        ));
    }
    if name.starts_with('.') {
        return Err(format!("{what} {name:?}: can't start with a dot"));
    }
    match name
        .chars()
        .find(|c| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')))
    {
        Some(c) => Err(format!(
            "{what} {name:?}: {c:?} is not allowed (use A-Z a-z 0-9 _ - .)"
        )),
        None => Ok(()),
    }
}

/// The name a processor declares (as a read or a write) to get the play world's [`SaveCache`].
pub const SAVE_CACHE: &str = "SaveCache";

/// One user's slots.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "UserSlots", default)]
pub struct UserSlots {
    /// The user (Unreal's user index).
    pub user: u32,
    /// Slot name → payload.
    pub slots: BTreeMap<String, SaveData>,
}

/// Every save and the settings of a play world: loaded once when play starts, changed by save
/// commands, read synchronously by the processors that declare it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "SaveCache", default)]
#[serde(default)]
pub struct SaveCache {
    /// Users with at least one slot, by user.
    pub users: Vec<UserSlots>,
    /// The player's settings (defaults when none were saved).
    pub settings: UserSettings,
    /// The user folder's files (M21 21.58).
    pub files: crate::report::UserFiles,
}

impl SaveCache {
    /// `slot`'s payload, if it exists (Unreal's `LoadGameFromSlot`).
    pub fn read(&self, user: u32, slot: &str) -> Option<&SaveData> {
        self.user(user)?.slots.get(slot)
    }

    /// Whether `slot` exists (`DoesSaveGameExist`).
    pub fn exists(&self, user: u32, slot: &str) -> bool {
        self.read(user, slot).is_some()
    }

    /// `user`'s slot names, sorted.
    pub fn list(&self, user: u32) -> Vec<String> {
        self.user(user)
            .map(|u| u.slots.keys().cloned().collect())
            .unwrap_or_default()
    }

    /// Puts `data` in `slot` (unchecked: loading trusts the store's own checks).
    pub fn insert(&mut self, user: u32, slot: &str, data: SaveData) {
        let at = match self.users.binary_search_by_key(&user, |u| u.user) {
            Ok(at) => at,
            Err(at) => {
                let slots = BTreeMap::new();
                self.users.insert(at, UserSlots { user, slots });
                at
            }
        };
        self.users[at].slots.insert(slot.to_owned(), data);
    }

    /// Applies a write, a delete or a settings write, after checking it.
    pub fn apply(&mut self, op: &SaveOp) -> Result<(), String> {
        op.check()?;
        match op {
            SaveOp::Write { slot, user, data } => self.insert(*user, slot, data.clone()),
            SaveOp::Delete { slot, user } => {
                if let Ok(at) = self.users.binary_search_by_key(user, |u| u.user) {
                    self.users[at].slots.remove(slot);
                    if self.users[at].slots.is_empty() {
                        self.users.remove(at);
                    }
                }
            }
            SaveOp::WriteSettings(settings) => self.settings = (**settings).clone(),
            SaveOp::Report(report) => self.files.apply(report)?,
        }
        Ok(())
    }

    fn user(&self, user: u32) -> Option<&UserSlots> {
        let at = self.users.binary_search_by_key(&user, |u| u.user).ok()?;
        Some(&self.users[at])
    }
}

/// How the game window is shown (Unreal's `EWindowMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "WindowMode")]
pub enum WindowMode {
    /// A window with a frame.
    #[default]
    Windowed,
    /// Exclusive fullscreen.
    Fullscreen,
    /// A borderless window covering the screen.
    WindowedFullscreen,
}

/// The player's settings, persisted between runs (Unreal's `UGameUserSettings`); `custom` holds
/// the game's own sections and keys (Godot's `ConfigFile`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "UserSettings", default)]
#[serde(default)]
pub struct UserSettings {
    /// Format version ([`SETTINGS_VERSION`]).
    pub version: u32,
    /// Window mode.
    pub window_mode: WindowMode,
    /// Width and height in pixels; `[0, 0]` is the desktop's.
    pub resolution: [u32; 2],
    /// Wait for vertical sync.
    pub vsync: bool,
    /// Frames per second at most; 0 is no limit.
    pub frame_rate_limit: f32,
    /// Render resolution scale, 0.25 to 2.
    pub resolution_scale: f32,
    /// Overall quality, 0 (low) to [`MAX_QUALITY`] (cinematic): a ceiling on what the project
    /// asks for.
    pub quality: u8,
    /// Master volume, 0 to 1.
    pub master_volume: f32,
    /// The game's own settings: section → key → value.
    pub custom: BTreeMap<String, BTreeMap<String, serde_json::Value>>,
    /// The player's own bindings by action, as `Binding` JSON (M21 21.33; Unreal's
    /// `UEnhancedInputUserSettings` key profile): applied above every mapping context whenever
    /// these settings are applied.
    pub input_mappings: BTreeMap<String, Vec<serde_json::Value>>,
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            window_mode: WindowMode::Windowed,
            resolution: [0, 0],
            vsync: true,
            frame_rate_limit: 0.0,
            resolution_scale: 1.0,
            quality: 3,
            master_volume: 1.0,
            custom: BTreeMap::new(),
            input_mappings: BTreeMap::new(),
        }
    }
}

impl UserSettings {
    /// A game setting (`ConfigFile.get_value`).
    pub fn get(&self, section: &str, key: &str) -> Option<&serde_json::Value> {
        self.custom.get(section)?.get(key)
    }

    /// Sets a game setting (`ConfigFile.set_value`).
    pub fn set(&mut self, section: &str, key: &str, value: serde_json::Value) {
        self.custom
            .entry(section.to_owned())
            .or_default()
            .insert(key.to_owned(), value);
    }

    /// Checks every value's range (Unreal's `ValidateSettings`).
    pub fn check(&self) -> Result<(), String> {
        if self.version == 0 || self.version > SETTINGS_VERSION {
            return Err(format!(
                "settings version {} (this engine reads 1 to {SETTINGS_VERSION})",
                self.version
            ));
        }
        let finite_in = |v: f32, lo: f32, hi: f32| v.is_finite() && (lo..=hi).contains(&v);
        if !finite_in(self.frame_rate_limit, 0.0, 1000.0) {
            return Err(format!(
                "frame_rate_limit {} is not 0 to 1000",
                self.frame_rate_limit
            ));
        }
        if !finite_in(self.resolution_scale, 0.25, 2.0) {
            return Err(format!(
                "resolution_scale {} is not 0.25 to 2",
                self.resolution_scale
            ));
        }
        if !finite_in(self.master_volume, 0.0, 1.0) {
            return Err(format!(
                "master_volume {} is not 0 to 1",
                self.master_volume
            ));
        }
        if self.quality > MAX_QUALITY {
            return Err(format!("quality {} is above {MAX_QUALITY}", self.quality));
        }
        if let Some(action) = self.input_mappings.keys().find(|a| a.is_empty()) {
            return Err(format!("input_mappings has an action named {action:?}"));
        }
        if (self.resolution[0] == 0) != (self.resolution[1] == 0) {
            return Err(format!(
                "resolution {:?}: both or neither must be 0",
                self.resolution
            ));
        }
        Ok(())
    }
}

/// The settings in effect in a play world (a world resource; M21 21.33): Unreal's
/// `ApplySettings` puts a `UGameUserSettings` into effect. The saves module applies the loaded
/// settings when it seeds the cache, scripts apply others with `ApplySettings` commands, and the
/// engine's renderer and input follow whenever `generation` changes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AppliedSettings {
    /// The settings in effect.
    pub settings: UserSettings,
    /// Counts applications, so followers notice a change without comparing.
    pub generation: u64,
}

impl AppliedSettings {
    /// Puts `settings` into effect (checked first).
    pub fn apply(&mut self, settings: UserSettings) -> Result<(), String> {
        settings.check()?;
        self.settings = settings;
        self.generation += 1;
        Ok(())
    }
}

/// A save command a run issued: it changes the run's [`SaveCache`] at once, and the world's and
/// the files at the end of the phase.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SaveOp {
    /// Writes a slot (Unreal's `SaveGameToSlot`).
    Write {
        /// The slot.
        slot: String,
        /// The user.
        user: u32,
        /// The payload.
        data: SaveData,
    },
    /// Deletes a slot (`DeleteGameInSlot`); deleting a missing slot is not an error.
    Delete {
        /// The slot.
        slot: String,
        /// The user.
        user: u32,
    },
    /// Writes the settings (`UGameUserSettings::SaveSettings`).
    WriteSettings(Box<UserSettings>),
    /// Writes under the user folder's reports (M21 21.58).
    Report(crate::report::ReportOp),
}

impl SaveOp {
    /// Checks slot names, payloads and settings.
    pub fn check(&self) -> Result<(), String> {
        match self {
            Self::Write { slot, data, .. } => check_slot(slot).and(data.check()),
            Self::Delete { slot, .. } => check_slot(slot),
            Self::WriteSettings(settings) => settings.check(),
            Self::Report(report) => report.check(),
        }
    }

    /// The op's name in logs.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Write { .. } => "write",
            Self::Delete { .. } => "delete",
            Self::WriteSettings(_) => "write-settings",
            Self::Report(report) => report.name(),
        }
    }
}

/// A save command a run issued, as it applies at the end of the run's phase.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueuedSave {
    /// `script:<module>`.
    pub actor: String,
    /// The tick the run was in.
    pub tick: u64,
    /// The op.
    pub op: SaveOp,
}

#[cfg(test)]
mod tests;
