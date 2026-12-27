//! Save games and user settings (M21 21.26, ADR-0445), after Unreal's `USaveGame` /
//! `UGameplayStatics::SaveGameToSlot` family and `UGameUserSettings`: a per-user folder
//! ([`UserFolder`]), slot files written atomically ([`SaveStore`]), persisted settings with
//! defaults, and, through [`SavesModule`], each play world's save cache (seeded once from the
//! folder, or in a replay from its recording; scripts read it synchronously) and the handler
//! that writes script saves out ([`PlaySaves`]).

mod document;
mod error;
mod folder;
mod methods;
mod module;
mod play;
mod reports;
mod store;

pub use concordia_script_protocol::save::{
    SaveCache, SaveData, SaveFormat, UserSettings, UserSlots, WindowMode, check_slot,
};
pub use document::{SAVE_VERSION, SaveDocument, decode_save, encode_save};
pub use error::SaveError;
pub use folder::{Os, PlatformEnv, UserFolder};
pub use methods::{
    SaveDelete, SaveDeleteParams, SaveDeleteResult, SaveList, SaveListParams, SaveListResult,
    SaveRead, SaveReadParams, SaveReadResult, SaveWrite, SaveWriteParams, SaveWriteResult,
    SettingsGet, SettingsGetParams, SettingsGetResult, SettingsSet, SettingsSetParams,
};
pub use module::{SEED_SYSTEM, SavesModule, register_types};
pub use play::{PlaySaves, SNAPSHOT_SOURCE};
pub use reports::PendingCaptures;
pub use store::{SETTINGS_FILE, SLOT_EXTENSION, SaveStore};
