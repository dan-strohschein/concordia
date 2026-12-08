//! Notify edits on an imported clip: its events and tracks live in the model's `.import.ron`
//! (`clip_events`, `clip_notify_tracks`), so the model re-imports with them (ADR-0421).

use std::path::Path;

use concordia_api::{ApiError, CallCtx, Engine};
use concordia_assets::{AssetDb, AssetRef, ClipData, NotifyLayout, Sidecar};
use serde_json::{Map, Value, json};

use super::apply::{ClipApplyResult, refused};
use crate::clip_text::{ClipEdit, EditError, Notifies};
use crate::key_methods::invalid;
use crate::posing::DEFAULT_IMPORTED_RATE;

/// Applies notify `edits` to imported clip `asset` (motion edits are refused) as one edit of its
/// model's sidecar.
pub(super) fn apply_to_imported(
    engine: &mut Engine,
    ctx: &CallCtx,
    label: &str,
    asset: &AssetRef,
    data: &ClipData,
    edits: &[ClipEdit],
) -> Result<ClipApplyResult, ApiError> {
    let name = clip_name(asset)?;
    let path = format!("{}{}", model_path(engine, asset)?, Sidecar::SUFFIX);
    let mut sidecar = read_sidecar(engine, &path)?;
    let rate = data
        .frame_rate
        .filter(|r| r.is_finite() && *r > 0.0)
        .unwrap_or(DEFAULT_IMPORTED_RATE);
    let layout = stored_layout(&sidecar.settings, &name)?;
    let mut notifies = Notifies::of_imported(&data.events, &layout, rate);
    for (i, edit) in edits.iter().enumerate() {
        if edit.is_motion() {
            let message =
                "an imported clip's motion is read-only; anim.clip_copy makes an editable copy";
            return Err(refused(i, EditError::at("", message)));
        }
        notifies
            .apply(edit, data.duration * rate)
            .map_err(|e| refused(i, e))?;
    }
    let (mut events, layout) = notifies.into_imported(rate);
    events
        .iter_mut()
        .for_each(|e| e.time = e.time.min(data.duration));
    store(&mut sidecar.settings, &name, json!(events), layout)?;
    let text = sidecar
        .to_text(Path::new(&path))
        .map_err(|e| invalid(e.to_string()))?;
    let written = engine.write_text(ctx, label, &path, Sidecar::SUFFIX, &text)?;
    Ok(ClipApplyResult { path, written })
}

/// `<name>` of `asset:<id>#clip/<name>`.
fn clip_name(asset: &AssetRef) -> Result<String, ApiError> {
    asset
        .sub_path()
        .and_then(|s| s.strip_prefix("clip/"))
        .map(str::to_owned)
        .ok_or_else(|| {
            invalid(format!("{asset} isn't a clip (asset:<id>#clip/<name>)")).at("/clip")
        })
}

/// The project path of the model `asset` was imported from.
fn model_path(engine: &mut Engine, asset: &AssetRef) -> Result<String, ApiError> {
    let db = engine
        .state_mut::<AssetDb>()
        .ok_or_else(|| invalid("editing imported clips needs [assets]"))?;
    asset
        .id()
        .and_then(|id| db.path_of(id))
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .ok_or_else(|| invalid(format!("{asset} isn't an imported asset")).at("/clip"))
}

fn read_sidecar(engine: &Engine, path: &str) -> Result<Sidecar, ApiError> {
    let text = engine
        .read_text(path, Sidecar::SUFFIX)?
        .ok_or_else(|| invalid(format!("{path} is missing; import the model first")).at("/clip"))?;
    Sidecar::from_text(&text, Path::new(path)).map_err(|e| invalid(e.to_string()).at("/clip"))
}

/// The clip's stored notify tracks (none yet: empty).
fn stored_layout(settings: &Value, clip: &str) -> Result<NotifyLayout, ApiError> {
    match settings.get("clip_notify_tracks").and_then(|t| t.get(clip)) {
        None => Ok(NotifyLayout::default()),
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|e| invalid(format!("clip_notify_tracks {clip:?}: {e}")).at("/clip")),
    }
}

/// Writes the clip's events and layout into the settings (an empty layout is left out).
fn store(
    settings: &mut Value,
    clip: &str,
    events: Value,
    layout: NotifyLayout,
) -> Result<(), ApiError> {
    if !settings.is_object() {
        *settings = Value::Object(Map::new());
    }
    let object = settings
        .as_object_mut()
        .ok_or_else(|| invalid("the sidecar's settings aren't an object"))?;
    entry(object, "clip_events").insert(clip.to_owned(), events);
    let tracks = entry(object, "clip_notify_tracks");
    match layout.is_empty() {
        true => {
            tracks.remove(clip);
        }
        false => {
            let layout = serde_json::to_value(layout).map_err(|e| invalid(e.to_string()))?;
            tracks.insert(clip.to_owned(), layout);
        }
    }
    if tracks.is_empty() {
        object.remove("clip_notify_tracks");
    }
    Ok(())
}

fn entry<'a>(object: &'a mut Map<String, Value>, key: &str) -> &'a mut Map<String, Value> {
    let value = object
        .entry(key.to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    if !value.is_object() {
        *value = Value::Object(Map::new());
    }
    value
        .as_object_mut()
        .unwrap_or_else(|| unreachable!("made an object above"))
}

/// An imported clip's notify tracks, from its model's sidecar.
pub(crate) fn imported_layout(
    engine: &mut Engine,
    asset: &AssetRef,
) -> Result<NotifyLayout, ApiError> {
    let name = clip_name(asset)?;
    let path = format!("{}{}", model_path(engine, asset)?, Sidecar::SUFFIX);
    let sidecar = read_sidecar(engine, &path)?;
    stored_layout(&sidecar.settings, &name)
}
