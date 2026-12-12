//! Run-time input-map edits (M21 21.33), the Enhanced Input way. The play world's map is built
//! from layers: the project's map with the scripts' per-action edits, then mapping contexts by
//! priority (a context's action replaces a same-named one below it; Unreal's
//! `AddMappingContext` / `RemoveMappingContext`), then the player's own bindings (Unreal's
//! player-mapped keys, persisted in `UserSettings::input_mappings` and applied with the
//! settings). Scripts raise [`InputMapEdit`]; `input.map_edits` applies them at the start of the
//! next tick, before sampling, so edits replay with the scripts that make them.

use std::collections::BTreeMap;

use concordia_script_protocol::input_map::{InputMapEdit, InputMapOp};
use concordia_script_protocol::save::AppliedSettings;
use concordia_terra::{SystemCtx, World};
use serde::de::DeserializeOwned;

use crate::consumed::ConsumedActions;
use crate::error::InputError;
use crate::map::{ActionDef, Binding, InputMap};
use crate::sampler::InputSampler;
use crate::trigger::ActionTriggers;

/// The name of the system that applies edits.
pub const MAP_EDITS_SYSTEM: &str = "input.map_edits";

/// The layers the play world's input map is built from (a play-world resource).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct InputMapLayers {
    /// The project's map (`concordia.toml`'s input map).
    project: InputMap,
    /// The project's map with the scripts' per-action edits.
    edited: InputMap,
    /// Mapping contexts by name: priority and actions.
    contexts: BTreeMap<String, (i32, InputMap)>,
    /// The player's bindings by action.
    player: BTreeMap<String, Vec<Binding>>,
    /// The settings generation the player's bindings came from.
    settings: Option<u64>,
}

impl InputMapLayers {
    /// Layers over the project's map, with no edits.
    pub fn new(project: InputMap) -> Self {
        Self {
            edited: project.clone(),
            project,
            ..Self::default()
        }
    }

    /// Applies `op` to the layers (the map isn't rebuilt or checked yet).
    pub fn apply(&mut self, op: &InputMapOp) -> Result<(), InputError> {
        match op {
            InputMapOp::AddAction { action, definition } => {
                let def: ActionDef = from_json(definition, "action")?;
                self.edited.actions.insert(action.clone(), def);
            }
            InputMapOp::RemoveAction(action) => {
                self.edited.actions.remove(action);
            }
            InputMapOp::AddBinding { action, binding } => {
                let binding: Binding = from_json(binding, "binding")?;
                let def = self.edited_action(action)?;
                if !def.bindings.contains(&binding) {
                    def.bindings.push(binding);
                }
            }
            InputMapOp::RemoveBinding { action, binding } => {
                let binding: Binding = from_json(binding, "binding")?;
                self.edited_action(action)?
                    .bindings
                    .retain(|b| *b != binding);
            }
            InputMapOp::ClearBindings(action) => self.edited_action(action)?.bindings.clear(),
            InputMapOp::AddContext {
                context,
                priority,
                actions,
            } => {
                let map: InputMap = from_json(actions, "context")?;
                self.contexts.insert(context.clone(), (*priority, map));
            }
            InputMapOp::RemoveContext(context) => {
                self.contexts.remove(context);
            }
            InputMapOp::SetPlayerBindings { action, bindings } => {
                self.set_player(action, bindings)?;
            }
            InputMapOp::Reset => *self = Self::new(self.project.clone()),
        }
        Ok(())
    }

    /// Replaces every player binding with `mappings` (from applied settings).
    pub fn set_player_mappings(
        &mut self,
        mappings: &BTreeMap<String, Vec<serde_json::Value>>,
    ) -> Result<(), InputError> {
        let mut player = BTreeMap::new();
        for (action, bindings) in mappings {
            player.insert(action.clone(), bindings_of(bindings)?);
        }
        self.player = player;
        Ok(())
    }

    /// The map the layers make, validated.
    pub fn build(&self) -> Result<InputMap, InputError> {
        let mut map = self.edited.clone();
        let mut contexts: Vec<(&String, &(i32, InputMap))> = self.contexts.iter().collect();
        contexts.sort_by_key(|(name, (priority, _))| (*priority, *name));
        for (_, (_, context)) in contexts {
            map.actions.extend(context.actions.clone());
        }
        for (action, bindings) in &self.player {
            if let Some(def) = map.actions.get_mut(action) {
                def.bindings.clone_from(bindings);
            }
        }
        map.validate()?;
        Ok(map)
    }

    fn edited_action(&mut self, action: &str) -> Result<&mut ActionDef, InputError> {
        let known: Vec<String> = self.edited.action_names().map(str::to_owned).collect();
        self.edited
            .actions
            .get_mut(action)
            .ok_or_else(|| InputError::UnknownAction {
                action: action.to_owned(),
                known,
            })
    }

    fn set_player(
        &mut self,
        action: &str,
        bindings: &[serde_json::Value],
    ) -> Result<(), InputError> {
        match bindings.is_empty() {
            true => self.player.remove(action),
            false => self
                .player
                .insert(action.to_owned(), bindings_of(bindings)?),
        };
        Ok(())
    }
}

fn bindings_of(values: &[serde_json::Value]) -> Result<Vec<Binding>, InputError> {
    values.iter().map(|v| from_json(v, "binding")).collect()
}

fn from_json<T: DeserializeOwned>(value: &serde_json::Value, what: &str) -> Result<T, InputError> {
    serde_json::from_value(value.clone()).map_err(|e| InputError::Parse(format!("{what}: {e}")))
}

/// Applies this tick's [`InputMapEdit`]s and any newly applied player bindings, then swaps the
/// rebuilt map into the sampler; an edit that fails, or leaves an invalid map, is dropped with a
/// warning.
pub(crate) fn apply_map_edits(world: &mut World, ctx: &SystemCtx<'_>) {
    let edits = world.signals::<InputMapEdit>().to_vec();
    let settings = world
        .resource::<AppliedSettings>()
        .map(|a| (a.generation, a.settings.input_mappings.clone()));
    let Some(layers) = world.resource_mut::<InputMapLayers>() else {
        return;
    };
    let before = layers.clone();
    if let Some((generation, mappings)) = settings
        && layers.settings != Some(generation)
    {
        layers.settings = Some(generation);
        if let Err(e) = layers.set_player_mappings(&mappings) {
            warn(ctx, "applied settings' input_mappings", &e);
        }
    }
    for (_, edit) in edits {
        let mut next = layers.clone();
        match next.apply(&edit.op).and_then(|()| next.build().map(drop)) {
            Ok(()) => *layers = next,
            Err(e) => warn(ctx, "input map edit", &e),
        }
    }
    if *layers == before {
        return;
    }
    let map = match layers.build() {
        Ok(map) => map,
        Err(e) => {
            warn(ctx, "player bindings", &e);
            layers.player.clear();
            match layers.build() {
                Ok(map) => map,
                Err(_) => return,
            }
        }
    };
    world.insert_resource(ConsumedActions::new(&map));
    world.insert_resource(ActionTriggers::new(&map));
    if let Some(sampler) = world.resource_mut::<InputSampler>() {
        sampler.set_map(map);
    }
}

fn warn(ctx: &SystemCtx<'_>, what: &str, error: &InputError) {
    tracing::warn!(target: "concordia::input", tick = ctx.tick.0, what, %error, "input map edit dropped");
}
