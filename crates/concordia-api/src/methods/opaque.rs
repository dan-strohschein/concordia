//! Opaque components in component methods (ADR-0142): read-only, shown with `opaque: true`.

use concordia_evolve_api::PluginId;
use serde_json::{Value, json};

use super::{EntityRef, WorldSel, resolve, world_of};
use crate::engine::{Engine, internal};
use crate::error::{ApiError, ApiErrorKind};

/// Refuses a write to `component` when it belongs to a known plugin that is not loaded.
pub(super) fn refuse_write(engine: &Engine, component: &str) -> Result<(), ApiError> {
    match unloaded_plugin(engine, component) {
        Some(plugin) => Err(missing_plugin(component, &plugin)),
        None => Ok(()),
    }
}

/// Refuses adding or replacing `component` on an entity that keeps it opaque: a value that
/// didn't fit its type when its plugin was enabled again (ADR-0142).
pub(super) fn refuse_beside_opaque(
    engine: &Engine,
    world: Option<WorldSel>,
    entity: &EntityRef,
    component: &str,
) -> Result<(), ApiError> {
    match view(engine, world, entity, component)? {
        None => Ok(()),
        Some(_) => Err(ApiError::new(
            ApiErrorKind::NotPermitted,
            format!(
                "this entity keeps {component} opaque (read-only): its saved value doesn't fit \
                 the loaded type; fix the value in the scene file, then scene.open it again"
            ),
        )
        .with("component", json!(component))),
    }
}

/// The known plugin `component` belongs to when that plugin isn't loaded: its type is not
/// registered, or the plugin is inactive (disabled or failed) though its type still is.
fn unloaded_plugin(engine: &Engine, component: &str) -> Option<PluginId> {
    let options = engine.scene_read_options();
    let plugin = options.plugin_of(component)?;
    let registered = super::require_component(engine, component).is_ok();
    (!registered || options.is_inactive(plugin)).then(|| plugin.clone())
}

/// `NotPermitted`, naming the plugin and how to enable it.
fn missing_plugin(component: &str, plugin: &PluginId) -> ApiError {
    let mut err = ApiError::new(
        ApiErrorKind::NotPermitted,
        format!(
            "{component} belongs to plugin {plugin}, which is not loaded; its values are kept \
             read-only (opaque) until the plugin is enabled"
        ),
    )
    .with("plugin", json!(plugin.as_str()))
    .with("component", json!(component));
    err.data.suggestions = vec![
        format!("concordia plugin add {plugin}"),
        format!("plugin.enable {{\"id\": \"{plugin}\"}}"),
    ];
    err
}

/// The entity's opaque `component` as `{opaque: true, plugin, ron}`, if it has one.
pub(super) fn view(
    engine: &Engine,
    world: Option<WorldSel>,
    entity: &EntityRef,
    component: &str,
) -> Result<Option<Value>, ApiError> {
    let Ok(world) = world_of(engine, world) else {
        return Ok(None);
    };
    let Ok(id) = resolve(world, entity) else {
        return Ok(None);
    };
    let kept = concordia_scene::opaque_components(world, id).map_err(internal)?;
    Ok(kept
        .get(component)
        .map(|c| json!({"opaque": true, "plugin": c.plugin().as_str(), "ron": c.value().to_ron()})))
}
