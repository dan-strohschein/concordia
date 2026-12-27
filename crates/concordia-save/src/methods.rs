//! `save.write`, `save.read`, `save.list`, `save.delete`, `settings.get` and `settings.set` (M19
//! 19.6): the Engine API over the game's [`SaveStore`]. Writes carry an actor, reach the folder
//! through [`SaveStore::apply`] (the path script saves take) and a live play world's seeded save
//! cache, so the running game sees them; `settings.set` puts the settings into effect through
//! the play world's `AppliedSettings`. Engine API writes are not recorded in replays.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, Method, MethodInfo};
use concordia_command::Actor;
use concordia_core::external::ExternalInputs;
use concordia_reflect::Reflect;
use concordia_script::PlaySaveCache;
use concordia_script_protocol::save::{
    AppliedSettings, SaveData, SaveFormat, SaveOp, UserSettings,
};
use concordia_terra::World;
use serde::{Deserialize, Serialize};

use crate::{SaveError, SaveStore};

/// The saves module's engine state: the store its methods use.
#[derive(Debug, Clone)]
pub(crate) struct Saves(pub(crate) SaveStore);

/// Write a save slot in the game's per-user folder (Unreal's SaveGameToSlot): text in json, ron or text format, or base64 for bytes. A running game's save cache sees it at once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SaveWrite;

/// `save.write` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct SaveWriteParams {
    /// The slot: 1 to 64 of A-Z a-z 0-9 _ - . (no leading dot), e.g. slot1.
    pub slot: String,
    /// The user index (default 0).
    pub user: Option<u32>,
    /// Json (default), Ron, Text or Bytes.
    pub format: Option<SaveFormat>,
    /// The payload for a text format, e.g. {"gold": 42}.
    pub text: Option<String>,
    /// The payload for Bytes, base64-encoded.
    pub base64: Option<String>,
    /// Who writes (defaults to the session's).
    pub actor: Option<Actor>,
}

/// `save.write` and `settings.set` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SaveWriteResult {
    /// The file written, inside the game's per-user folder.
    pub file: String,
}

/// Read a save slot from the game's per-user folder (LoadGameFromSlot).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SaveRead;

/// `save.read` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct SaveReadParams {
    /// The slot, e.g. slot1.
    pub slot: String,
    /// The user index (default 0).
    pub user: Option<u32>,
}

/// `save.read` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SaveReadResult {
    /// Whether the slot exists.
    pub exists: bool,
    /// The payload's format, when it exists.
    pub format: Option<SaveFormat>,
    /// The payload of a text format.
    pub text: Option<String>,
    /// The payload of Bytes, base64-encoded.
    pub base64: Option<String>,
}

/// List a user's save slots and every user that has saves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SaveList;

/// `save.list` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct SaveListParams {
    /// The user index (default 0).
    pub user: Option<u32>,
}

/// `save.list` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SaveListResult {
    /// The user's slots, sorted.
    pub slots: Vec<String>,
    /// Users with a save folder, sorted.
    pub users: Vec<u32>,
}

/// Delete a save slot (DeleteGameInSlot); deleting a missing slot is not an error.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SaveDelete;

/// `save.delete` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct SaveDeleteParams {
    /// The slot, e.g. slot1.
    pub slot: String,
    /// The user index (default 0).
    pub user: Option<u32>,
    /// Who deletes (defaults to the session's).
    pub actor: Option<Actor>,
}

/// `save.delete` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SaveDeleteResult {
    /// Whether the slot existed.
    pub deleted: bool,
}

/// The player's saved settings (UGameUserSettings) and, while playing, the settings in effect.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SettingsGet;

/// `settings.get` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct SettingsGetParams {}

/// `settings.get` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SettingsGetResult {
    /// The saved settings (defaults when none were saved).
    pub settings: UserSettings,
    /// The play world's settings in effect, when one runs.
    pub applied: Option<UserSettings>,
}

/// Save the player's settings and put them into effect in the running game (SaveSettings and ApplySettings). Pass the whole settings, e.g. from settings.get.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SettingsSet;

/// `settings.set` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct SettingsSetParams {
    /// The settings (fields left out take their defaults).
    pub settings: UserSettings,
    /// Put them into effect in the play world too (default true).
    pub apply: Option<bool>,
    /// Who changes them (defaults to the session's).
    pub actor: Option<Actor>,
}

impl Method for SaveWrite {
    const NAME: &'static str = "save.write";
    const MUTATES: bool = true;
    type Params = SaveWriteParams;
    type Result = SaveWriteResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: SaveWriteParams,
    ) -> Result<SaveWriteResult, ApiError> {
        let user = p.user.unwrap_or(0);
        let data = payload(p.format.unwrap_or_default(), p.text, p.base64)?;
        let file = store(engine)?.slot_path(user, &p.slot).map_err(at_slot)?;
        let op = SaveOp::Write {
            slot: p.slot,
            user,
            data,
        };
        apply(engine, ctx, op)?;
        Ok(SaveWriteResult {
            file: file.display().to_string(),
        })
    }
}

impl Method for SaveRead {
    const NAME: &'static str = "save.read";
    const MUTATES: bool = false;
    type Params = SaveReadParams;
    type Result = SaveReadResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: SaveReadParams,
    ) -> Result<SaveReadResult, ApiError> {
        let data = store(engine)?
            .read(p.user.unwrap_or(0), &p.slot)
            .map_err(at_slot)?;
        Ok(read_result(data))
    }
}

impl Method for SaveList {
    const NAME: &'static str = "save.list";
    const MUTATES: bool = false;
    type Params = SaveListParams;
    type Result = SaveListResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: SaveListParams,
    ) -> Result<SaveListResult, ApiError> {
        let store = store(engine)?;
        Ok(SaveListResult {
            slots: store.list(p.user.unwrap_or(0)).map_err(api_error)?,
            users: store.users().map_err(api_error)?,
        })
    }
}

impl Method for SaveDelete {
    const NAME: &'static str = "save.delete";
    const MUTATES: bool = true;
    type Params = SaveDeleteParams;
    type Result = SaveDeleteResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: SaveDeleteParams,
    ) -> Result<SaveDeleteResult, ApiError> {
        let user = p.user.unwrap_or(0);
        let deleted = store(engine)?.exists(user, &p.slot).map_err(at_slot)?;
        apply(engine, ctx, SaveOp::Delete { slot: p.slot, user })?;
        Ok(SaveDeleteResult { deleted })
    }
}

impl Method for SettingsGet {
    const NAME: &'static str = "settings.get";
    const MUTATES: bool = false;
    type Params = SettingsGetParams;
    type Result = SettingsGetResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        _: SettingsGetParams,
    ) -> Result<SettingsGetResult, ApiError> {
        let settings = store(engine)?.read_settings().map_err(api_error)?;
        let applied = engine
            .world(concordia_api::WorldSel::play)
            .ok()
            .and_then(|w| w.resource::<AppliedSettings>())
            .map(|a| a.settings.clone());
        Ok(SettingsGetResult { settings, applied })
    }
}

impl Method for SettingsSet {
    const NAME: &'static str = "settings.set";
    const MUTATES: bool = true;
    type Params = SettingsSetParams;
    type Result = SaveWriteResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: SettingsSetParams,
    ) -> Result<SaveWriteResult, ApiError> {
        p.settings
            .check()
            .map_err(|m| invalid(format!("settings: {m}"), "/settings"))?;
        let file = store(engine)?.settings_path();
        let settings = p.settings.clone();
        apply(engine, ctx, SaveOp::WriteSettings(Box::new(p.settings)))?;
        if p.apply != Some(false)
            && let (_, Some(world)) = engine.state_and_play_mut::<Saves>()
        {
            concordia_script::apply_settings(world, settings)
                .map_err(|m| invalid(format!("settings: {m}"), "/settings"))?;
        }
        Ok(SaveWriteResult {
            file: file.display().to_string(),
        })
    }
}

/// The saves module's store.
fn store(engine: &Engine) -> Result<&SaveStore, ApiError> {
    engine.state::<Saves>().map(|s| &s.0).ok_or_else(|| {
        ApiError::new(
            ApiErrorKind::Internal,
            "the saves module's store is missing",
        )
    })
}

/// Checks `op`, carries it out in the folder and in a live play world's seeded cache, and logs
/// it with the caller's actor.
fn apply(engine: &mut Engine, ctx: &CallCtx, op: SaveOp) -> Result<(), ApiError> {
    let actor = ctx.actor()?.to_string();
    op.check().map_err(|m| invalid(m, pointer_of(&op)))?;
    store(engine)?.apply(&op).map_err(api_error)?;
    if let (_, Some(world)) = engine.state_and_play_mut::<Saves>() {
        to_play_cache(world, &op);
    }
    tracing::info!(target: "concordia::saves", actor, op = op.name(), "save written through the Engine API");
    Ok(())
}

/// Applies `op` to `world`'s save cache once it is seeded, unless the world is a replay.
fn to_play_cache(world: &mut World, op: &SaveOp) {
    if world
        .resource::<ExternalInputs>()
        .is_some_and(ExternalInputs::is_playback)
    {
        return;
    }
    if let Some(cache) = world.resource_mut::<PlaySaveCache>()
        && cache.is_seeded()
        && let Err(error) = cache.apply(op)
    {
        tracing::warn!(target: "concordia::saves", error, "the play world's save cache refused an Engine API write");
    }
}

/// The payload `save.write` was given: `text` for a text format, `base64` for bytes.
fn payload(
    format: SaveFormat,
    text: Option<String>,
    base64: Option<String>,
) -> Result<SaveData, ApiError> {
    match (format.is_text(), text, base64) {
        (true, Some(text), None) => Ok(SaveData::text(format, text)),
        (false, None, Some(encoded)) => STANDARD
            .decode(encoded.as_bytes())
            .map(SaveData::bytes)
            .map_err(|e| invalid(format!("base64: {e}"), "/base64")),
        (true, _, _) => Err(invalid(
            format!("a {format:?} save takes text and no base64"),
            "/text",
        )),
        (false, _, _) => Err(invalid(
            "a Bytes save takes base64 and no text".into(),
            "/base64",
        )),
    }
}

/// `save.read`'s answer for a slot's payload.
fn read_result(data: Option<SaveData>) -> SaveReadResult {
    let Some(data) = data else {
        return SaveReadResult {
            exists: false,
            format: None,
            text: None,
            base64: None,
        };
    };
    let text = data.as_text().map(str::to_owned);
    let base64 = text.is_none().then(|| STANDARD.encode(&data.bytes));
    SaveReadResult {
        exists: true,
        format: Some(data.format),
        text,
        base64,
    }
}

/// Where in the params a refused op points.
fn pointer_of(op: &SaveOp) -> &'static str {
    match op {
        SaveOp::Write { slot, .. } | SaveOp::Delete { slot, .. }
            if crate::check_slot(slot).is_err() =>
        {
            "/slot"
        }
        SaveOp::Write { .. } => "/text",
        _ => "/settings",
    }
}

fn invalid(message: String, pointer: &str) -> ApiError {
    ApiError::new(ApiErrorKind::InvalidParams, message).at(pointer)
}

/// A store error naming the slot param when it is a bad name.
fn at_slot(e: SaveError) -> ApiError {
    match e {
        SaveError::Invalid(m) => invalid(m, "/slot"),
        e => api_error(e),
    }
}

fn api_error(e: SaveError) -> ApiError {
    match e {
        SaveError::Invalid(m) => ApiError::new(ApiErrorKind::InvalidParams, m),
        e => ApiError::new(ApiErrorKind::SceneIo, e.to_string()),
    }
}

/// The saves module's methods.
pub(crate) fn methods() -> Vec<MethodInfo> {
    vec![
        MethodInfo::of::<SaveDelete>(),
        MethodInfo::of::<SaveList>(),
        MethodInfo::of::<SaveRead>(),
        MethodInfo::of::<SaveWrite>(),
        MethodInfo::of::<SettingsGet>(),
        MethodInfo::of::<SettingsSet>(),
    ]
}
