//! A script processor: a Terra processor whose run is one protocol call. Its output is staged
//! in full (decoded and checked) before anything is applied, so a bad run changes nothing.

use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_core::id::EntityId;
use concordia_core::transient::TransientId;
use concordia_reflect::wire::WireColumn;
use concordia_reflect::{DynReflect, TypeInfo};
use concordia_scene::PrefabLibrary;
use concordia_script_protocol::subsystem::pack_rows;
use concordia_script_protocol::{
    AppliedSettings, AssetCommand, GameClock, HostWorld, QueryServices, QueuedAsset, QueuedSave,
    SAVE_CACHE, SaveOp, UserSettings, lookup_access, subsystem_access,
};
use concordia_script_protocol::{LevelInfo, WallClock, level};
use concordia_terra::{
    CommandBuffer, GamePause, Level, NamedQuery, Pending, Phase, Processor, ProcessorDecl,
    ReflectComponent, SimClock, StreamRequest, SystemCtx, TimeScale, View,
};

use crate::host::{Shared, Templates};
use crate::prefabs::PrefabFill;
use crate::saves::PlaySaveCache;
use crate::{Batch, Column, Command, RunOutput, ScriptFault, SignalColumn, TickContext, Value};

/// Every registered component and signal by name: its type and its operations.
pub(crate) type Types = BTreeMap<&'static str, (&'static TypeInfo, ReflectComponent)>;

/// One of a module's processors, scheduled in Terra like any other.
pub struct ScriptProcessor {
    pub(crate) decl: ProcessorDecl,
    pub(crate) shared: Arc<Shared>,
    pub(crate) query: NamedQuery,
    pub(crate) writes: Vec<&'static str>,
    /// How it declared the play world's save cache.
    pub(crate) saves: SaveAccess,
    /// Its subsystem and lookup columns (M21 21.32).
    pub(crate) sides: Vec<Side>,
    /// Received signal types by name (their versions come from `types`).
    pub(crate) receive_names: Vec<&'static str>,
    /// This run's snapshots of the host's types and templates (refreshed every run, so a
    /// reload's new type versions apply from the next tick).
    pub(crate) receives: Vec<&'static TypeInfo>,
    pub(crate) types: Arc<Types>,
    pub(crate) templates: Arc<Templates>,
}

impl std::fmt::Debug for ScriptProcessor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScriptProcessor")
            .field("name", &self.decl.name())
            .field("module", &self.shared.actor)
            .finish()
    }
}

/// How a processor declared the play world's save cache (`SaveCache`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SaveAccess {
    /// Not declared: no column; its save commands change the cache at the end of the phase.
    None,
    /// A read: the column.
    Read,
    /// A write: the column, and its save commands change the cache as its run applies, so later
    /// processors in the phase see them.
    Write,
}

/// A side column (M21 21.32): a subsystem's one row or every entity's value of a component,
/// fetched when the processor runs.
#[derive(Debug, Clone)]
pub(crate) struct Side {
    /// The component.
    pub(crate) info: &'static TypeInfo,
    /// Its access name in the batch (`subsystem:<name>`, `lookup:<name>`).
    pub(crate) column: String,
    /// A subsystem (exactly one row), not a lookup.
    pub(crate) single: bool,
    /// Writable (subsystems only).
    pub(crate) write: bool,
}

impl Side {
    pub(crate) fn subsystem(info: &'static TypeInfo, write: bool) -> Self {
        Self {
            info,
            column: subsystem_access(info.name),
            single: true,
            write,
        }
    }

    pub(crate) fn lookup(info: &'static TypeInfo) -> Self {
        Self {
            info,
            column: lookup_access(info.name),
            single: false,
            write: false,
        }
    }

    /// Its rows' ids and packed column, as of now.
    fn fetch(&self, view: &mut View<'_>) -> Result<(Vec<EntityId>, Vec<u8>), String> {
        let found = view
            .batch(&NamedQuery::fetch([self.info.name]).including_paused())
            .map_err(|e| e.to_string())?;
        if self.single && found.ids.len() != 1 {
            return Err(format!(
                "subsystem {}: {} entities hold it, not one (it exists from play start; \
                 don't despawn it or add it elsewhere)",
                self.info.name,
                found.ids.len()
            ));
        }
        let data = match found.columns.into_iter().next() {
            Some(column) => column.into_bytes(),
            None => Vec::new(),
        };
        let packed = pack_rows(&found.ids, &data);
        Ok((found.ids, packed))
    }
}

/// The batch's rows and each subsystem's entity (for its writes).
struct Collected {
    ids: Vec<EntityId>,
    batch: Batch,
    singles: BTreeMap<String, EntityId>,
}

/// A run's effects, checked and ready to apply.
struct Staged {
    writes: Vec<WireColumn>,
    /// Subsystem writes, each with its entity.
    singles: Vec<(EntityId, WireColumn)>,
    commands: CommandBuffer,
    /// Save ops to apply to the cache now (a [`SaveAccess::Write`] processor's).
    saves: Vec<SaveOp>,
}

impl Processor for ScriptProcessor {
    fn decl(&self) -> &ProcessorDecl {
        &self.decl
    }

    fn run(&mut self, view: &mut View<'_>, ctx: &SystemCtx<'_>) {
        let name = self.decl.name().to_owned();
        if self.shared.is_disabled(&name) {
            return;
        }
        let tick = ctx.tick.0;
        let outcome = self
            .refresh()
            .and_then(|()| self.run_once(view, ctx, &name));
        if let Err(fault) = outcome {
            self.shared.fault(&name, tick, fault);
        }
    }
}

impl ScriptProcessor {
    /// Takes the host's current types and templates.
    fn refresh(&mut self) -> Result<(), ScriptFault> {
        self.types = self.shared.types();
        self.templates = self.shared.templates();
        self.receives = self
            .receive_names
            .iter()
            .map(|n| {
                self.types.get(n).map(|(info, _)| *info).ok_or_else(|| {
                    ScriptFault::Protocol(format!("signal type {n} is no longer registered"))
                })
            })
            .collect::<Result<_, _>>()?;
        Ok(())
    }

    /// Collects the batch, calls the module, then stages and applies its output.
    fn run_once(
        &self,
        view: &mut View<'_>,
        ctx: &SystemCtx<'_>,
        name: &str,
    ) -> Result<(), ScriptFault> {
        let tick = ctx.tick.0;
        let Collected {
            ids,
            batch,
            singles,
        } = self.collect(view).map_err(ScriptFault::Protocol)?;
        let clock = view.resource::<SimClock>().ok().copied();
        let time = clock.map_or(0.0, |c| c.time);
        let tick_ctx = TickContext {
            tick,
            dt: ctx.dt,
            time,
            seed: crate::processor_seed(self.shared.config.session_seed, tick, name),
        };
        let world = Arc::new(HostWorld {
            services: view
                .resource::<QueryServices>()
                .cloned()
                .unwrap_or_default(),
            paused: view.resource::<GamePause>().is_ok_and(|p| p.paused),
            clock: clock.map(game_clock).unwrap_or_default(),
            level: view.resource::<Level>().map(level_info).unwrap_or_default(),
            wall_clock: view.resource::<WallClock>().ok().copied(),
            machine: view
                .resource::<concordia_script_protocol::report::MachineFacts>()
                .ok()
                .cloned(),
            entities: Some(self.shared.live_entities(view)),
        });
        let report = self.shared.module().run_in(name, &tick_ctx, &batch, world);
        self.shared.log(name, tick, report.logs);
        self.shared.meter(name, report.fuel);
        let output = report.result?;
        let prefabs = view
            .resource::<PrefabLibrary>()
            .cloned()
            .unwrap_or_default();
        let staged = self
            .stage(&output, ids.len(), &singles, &tick_ctx, &prefabs)
            .map_err(ScriptFault::Protocol)?;
        self.apply(view, &ids, staged)
            .map_err(ScriptFault::Protocol)
    }

    /// The declared columns of every match, the side columns and the delivered signals.
    fn collect(&self, view: &mut View<'_>) -> Result<Collected, String> {
        let found = match self.only_sides() {
            true => concordia_terra::Batch {
                ids: Vec::new(),
                columns: Vec::new(),
            },
            false => view.batch(&self.query).map_err(|e| e.to_string())?,
        };
        let mut columns: Vec<Column> = found
            .columns
            .into_iter()
            .map(|c| Column {
                name: c.info().name.to_owned(),
                data: c.into_bytes(),
            })
            .collect();
        for name in &self.query.fetch {
            if !columns.iter().any(|c| c.name == *name) {
                // A type the world never stored: no rows, so no bytes.
                columns.push(Column {
                    name: (*name).to_owned(),
                    data: Vec::new(),
                });
            }
        }
        let mut signals = Vec::with_capacity(self.receives.len());
        for info in &self.receives {
            let (targets, column) = view.signal_batch(info).map_err(|e| e.to_string())?;
            signals.push(SignalColumn {
                name: info.name.to_owned(),
                targets,
                data: column.into_bytes(),
            });
        }
        if self.saves != SaveAccess::None {
            columns.push(Column {
                name: SAVE_CACHE.to_owned(),
                data: save_column(view)?,
            });
        }
        let mut singles = BTreeMap::new();
        for side in &self.sides {
            let (ids, data) = side.fetch(view)?;
            if side.single {
                singles.insert(side.column.clone(), ids[0]);
            }
            columns.push(Column {
                name: side.column.clone(),
                data,
            });
        }
        let batch = Batch {
            ids: found.ids.clone(),
            columns,
            signals,
        };
        Ok(Collected {
            ids: found.ids,
            batch,
            singles,
        })
    }

    /// True when it declared side columns and no query of its own: its batch has no rows.
    fn only_sides(&self) -> bool {
        let q = &self.query;
        q.fetch.is_empty()
            && q.with.is_empty()
            && q.without.is_empty()
            && (!self.sides.is_empty() || self.saves != SaveAccess::None)
    }

    /// Decodes and checks every write and command; nothing touches the world yet.
    fn stage(
        &self,
        output: &RunOutput,
        rows: usize,
        singles: &BTreeMap<String, EntityId>,
        tick: &TickContext,
        prefabs: &PrefabLibrary,
    ) -> Result<Staged, String> {
        let mut writes: Vec<WireColumn> = Vec::with_capacity(output.writes.len());
        let mut single_writes = Vec::new();
        for column in &output.writes {
            if let Some(side) = self.sides.iter().find(|s| s.column == column.name) {
                single_writes.push(self.stage_single(side, column, singles)?);
                continue;
            }
            let Some(&name) = self.writes.iter().find(|w| **w == column.name) else {
                return Err(format!(
                    "wrote {}, which it did not declare as a write",
                    column.name
                ));
            };
            if writes.iter().any(|w| w.info().name == name) {
                return Err(format!("wrote {name} twice"));
            }
            let (info, _) = self.type_of(name)?;
            let decoded = WireColumn::from_bytes(info, rows, column.data.clone())
                .map_err(|e| format!("{name}: {e}"))?;
            writes.push(decoded);
        }
        if self.decl.phase() == Phase::Presentation && !output.commands.is_empty() {
            return Err("presentation processors can't record commands".into());
        }
        let commands = self.stage_commands(&output.commands, tick, prefabs)?;
        let saves = match self.saves {
            SaveAccess::Write => output
                .commands
                .iter()
                .filter_map(|c| match c {
                    Command::Save(op) => Some(op.clone()),
                    _ => None,
                })
                .collect(),
            SaveAccess::None | SaveAccess::Read => Vec::new(),
        };
        Ok(Staged {
            writes,
            singles: single_writes,
            commands,
            saves,
        })
    }

    /// Checks a subsystem write: declared as one, one row of the current type.
    fn stage_single(
        &self,
        side: &Side,
        column: &Column,
        singles: &BTreeMap<String, EntityId>,
    ) -> Result<(EntityId, WireColumn), String> {
        let name = &side.column;
        if !side.write {
            return Err(format!(
                "wrote {name}, which it did not declare as a write (use writes_subsystem)"
            ));
        }
        let id = *singles
            .get(name)
            .ok_or_else(|| format!("{name} was not in the batch"))?;
        let (info, _) = self.type_of(side.info.name)?;
        let decoded = WireColumn::from_bytes(info, 1, column.data.clone())
            .map_err(|e| format!("{name}: {e}"))?;
        Ok((id, decoded))
    }

    fn stage_commands(
        &self,
        commands: &[Command],
        tick: &TickContext,
        prefabs: &PrefabLibrary,
    ) -> Result<CommandBuffer, String> {
        let mut buffer = CommandBuffer::new();
        let reserved = reservations(commands, tick.seed)?;
        let mut spawned: Vec<Pending> = Vec::new();
        let mut made = 0;
        for command in commands {
            match command {
                Command::Spawn(values) => {
                    let entity = spawn(&mut buffer, &reserved, spawned.len());
                    for value in values {
                        let (ops, decoded) = self.decode(value)?;
                        buffer.insert_reflect(entity, ops, decoded);
                    }
                    spawned.push(entity);
                }
                Command::SpawnTemplate(name) => {
                    let template = self
                        .templates
                        .get(name)
                        .ok_or_else(|| format!("spawn-template: unknown template {name:?}"))?;
                    let entity = spawn(&mut buffer, &reserved, spawned.len());
                    template.record_onto(&mut buffer, entity);
                    spawned.push(entity);
                }
                Command::ReserveId { .. } => {}
                Command::Insert(target, value) => {
                    let target = resolve(*target, &spawned)?;
                    let (ops, decoded) = self.decode(value)?;
                    buffer.insert_reflect(target, ops, decoded);
                }
                Command::Remove(target, name) => {
                    let target = resolve(*target, &spawned)?;
                    let (info, _) = self.type_of(name)?;
                    buffer.remove_named(target, info.name);
                }
                Command::Despawn(target) => {
                    let target = resolve(*target, &spawned)?;
                    buffer.despawn(target);
                    buffer.edit_entity(target, |world, owner| {
                        crate::edits::despawn_owned(world, owner);
                        Ok(())
                    });
                }
                Command::Signal(target, value) => {
                    let target = resolve(*target, &spawned)?;
                    let (ops, decoded) = self.decode(value)?;
                    buffer.signal_reflect(target, ops, decoded);
                }
                Command::Asset(asset) => {
                    let queued = self.stage_asset(asset, &mut made, tick)?;
                    buffer.world(move |world| crate::assets::enqueue(world, queued));
                }
                Command::Save(op) => {
                    let queued = self.stage_save(op, tick)?;
                    let cached = self.saves == SaveAccess::Write;
                    buffer.world(move |world| crate::saves::apply(world, queued, cached));
                }
                &Command::SetPaused(paused) => {
                    buffer.world(move |world| {
                        world.insert_resource(GamePause { paused });
                    });
                }
                &Command::SetTimeDilation(dilation) => {
                    let scale = TimeScale::clamped(dilation)
                        .map_err(|e| format!("set-time-dilation: {e}"))?;
                    buffer.world(move |world| {
                        if let Some(clock) = world.resource_mut::<SimClock>() {
                            clock.time_scale = scale;
                        }
                    });
                }
                Command::ApplySettings(settings) => {
                    settings
                        .check()
                        .map_err(|e| format!("apply-settings: {e}"))?;
                    let settings: UserSettings = (**settings).clone();
                    buffer.world(move |world| apply_settings(world, settings));
                }
                Command::OpenLevel { scene, options } => {
                    level::check_scene(scene).map_err(|e| format!("open-level: {e}"))?;
                    level::check_options(options).map_err(|e| format!("open-level: {e}"))?;
                    let request = concordia_terra::TravelRequest {
                        scene: scene.clone(),
                        options: options.clone(),
                    };
                    buffer.world(move |world| concordia_terra::request_travel(world, request));
                }
                Command::StreamLevel { scene, load } => {
                    level::check_stream_scene(scene).map_err(|e| format!("stream-level: {e}"))?;
                    let request = match load {
                        true => StreamRequest::Load(scene.clone()),
                        false => StreamRequest::Unload(scene.clone()),
                    };
                    buffer.world(move |world| concordia_terra::request_stream(world, request));
                }
                Command::Body(op) => {
                    op.check().map_err(|e| format!("body: {e}"))?;
                    let op = *op;
                    buffer.world(move |world| crate::edits::queue_body(world, op));
                }
                Command::SetParent { child, parent } => {
                    let child = resolve(*child, &spawned)?;
                    match parent {
                        Some(parent) => {
                            let parent = resolve(*parent, &spawned)?;
                            buffer.edit_pair(child, parent, crate::edits::set_parent);
                        }
                        None => buffer.remove::<concordia_scene::builtin::Parent>(child),
                    }
                }
                Command::DespawnTree(target) => {
                    buffer.edit_entity(resolve(*target, &spawned)?, crate::edits::despawn_tree);
                }
                &Command::MoveChild { child, index } => {
                    buffer.edit_entity(resolve(child, &spawned)?, move |world, id| {
                        crate::edits::move_child(world, id, index)
                    });
                }
                &Command::SetCursorMode(mode) => {
                    buffer.world(move |world| {
                        world.insert_resource(mode);
                    });
                }
                Command::Patch {
                    target,
                    component,
                    patch,
                } => {
                    let target = resolve(*target, &spawned)?;
                    let patch = concordia_script_protocol::edit::check_patch(component, patch)?;
                    let (info, ops) = self.type_of(component)?;
                    buffer.edit_entity(target, move |world, id| {
                        crate::edits::patch(world, id, (info, ops), &patch)
                    });
                }
                Command::SpawnPrefab(spawn) => {
                    let root = resolve(spawn.root, &spawned)?;
                    let parent = spawn.parent.map(|p| resolve(p, &spawned)).transpose()?;
                    let overrides = spawn
                        .overrides
                        .iter()
                        .map(|o| {
                            let (ops, value) = self.decode(&o.value)?;
                            Ok((o.node.clone(), ops, value))
                        })
                        .collect::<Result<_, String>>()?;
                    PrefabFill::new(spawn, prefabs, Arc::clone(&self.types), overrides)
                        .map_err(|e| format!("spawn-prefab: {e}"))?
                        .record(&mut buffer, root, parent);
                }
            }
        }
        Ok(buffer)
    }

    /// Checks an asset command and names what it creates (the run's `made`-th create).
    fn stage_asset(
        &self,
        asset: &AssetCommand,
        made: &mut u32,
        tick: &TickContext,
    ) -> Result<QueuedAsset, String> {
        asset
            .op
            .check()
            .map_err(|e| format!("asset command: {e}"))?;
        let created = asset.op.creates().map(|kind| {
            let id = TransientId::scripted(kind, tick.seed, *made);
            *made += 1;
            id
        });
        Ok(QueuedAsset {
            actor: self.shared.actor.clone(),
            processor: self.decl.name().to_owned(),
            tick: tick.tick,
            created,
            command: asset.clone(),
        })
    }

    /// Checks a save command (slot names, payload, settings).
    fn stage_save(&self, op: &SaveOp, tick: &TickContext) -> Result<QueuedSave, String> {
        op.check().map_err(|e| format!("save command: {e}"))?;
        Ok(QueuedSave {
            actor: self.shared.actor.clone(),
            tick: tick.tick,
            op: op.clone(),
        })
    }

    fn type_of(&self, name: &str) -> Result<(&'static TypeInfo, ReflectComponent), String> {
        self.types
            .get(name)
            .copied()
            .ok_or_else(|| format!("{name} is not a registered component or signal"))
    }

    /// A one-row value as its component's value.
    fn decode(&self, value: &Value) -> Result<(ReflectComponent, Box<dyn DynReflect>), String> {
        let (info, ops) = self.type_of(&value.name)?;
        let fail = |e: concordia_reflect::wire::WireError| format!("{}: {e}", value.name);
        let column = WireColumn::from_bytes(info, 1, value.data.clone()).map_err(fail)?;
        Ok((ops, ops.from_wire(&column, 0).map_err(fail)?))
    }

    /// Writes the staged columns back to the batch rows, then queues the commands.
    fn apply(&self, view: &mut View<'_>, ids: &[EntityId], staged: Staged) -> Result<(), String> {
        for column in &staged.writes {
            view.write_batch(ids, column).map_err(|e| e.to_string())?;
        }
        for (id, column) in &staged.singles {
            view.write_batch(std::slice::from_ref(id), column)
                .map_err(|e| e.to_string())?;
        }
        // Without a cache (no `[saves]`) the end-of-phase op warns that nothing is written.
        if let Ok(cache) = view.resource_mut::<PlaySaveCache>() {
            for op in &staged.saves {
                cache.apply(op)?;
            }
        }
        if !staged.commands.is_empty() {
            view.commands()
                .map_err(|e| e.to_string())?
                .append(staged.commands);
        }
        Ok(())
    }
}

/// The clocks a run sees, from the world's clock as the tick began.
fn game_clock(clock: SimClock) -> GameClock {
    GameClock {
        game_time: clock.game_time,
        unpaused_time: clock.time,
        real_time: clock.real_time,
        real_dt: clock.step_seconds() as f32,
        time_dilation: clock.time_scale.get(),
    }
}

/// The level a run sees (M21 21.35).
fn level_info(level: &Level) -> LevelInfo {
    LevelInfo {
        scene: level.scene.clone(),
        options: level.options.clone(),
        travels: level.travels,
        entered_tick: level.entered_tick,
        loading: level.travel.as_ref().map(|t| match t.scene.is_empty() {
            true => level.scene.clone(),
            false => t.scene.clone(),
        }),
        streamed: level.streamed_scenes(),
    }
}

/// Puts checked `settings` into effect in `world` (its [`AppliedSettings`] resource).
fn apply_settings(world: &mut concordia_terra::World, settings: UserSettings) {
    if world.resource::<AppliedSettings>().is_none() {
        world.insert_resource(AppliedSettings::default());
    }
    if let Some(applied) = world.resource_mut::<AppliedSettings>()
        && let Err(error) = applied.apply(settings)
    {
        tracing::warn!(target: "concordia::script", error, "settings not applied");
    }
}

/// The play world's save cache as a one-row column (an empty cache when the world has none).
fn save_column(view: &View<'_>) -> Result<Vec<u8>, String> {
    match view.resource::<PlaySaveCache>() {
        Ok(cache) => cache.wire(),
        Err(_) => crate::saves::encode(&concordia_script_protocol::SaveCache::default()),
    }
}

/// The run's reserved spawn ids by spawn index (M21 21.38): each must be `spawn_id(seed, n)`
/// for an `n` the run spawns, reserved once.
fn reservations(commands: &[Command], seed: u64) -> Result<BTreeMap<usize, EntityId>, String> {
    let spawns = commands
        .iter()
        .filter(|c| matches!(c, Command::Spawn(_) | Command::SpawnTemplate(_)))
        .count();
    let mut reserved = BTreeMap::new();
    for command in commands {
        let &Command::ReserveId { spawn, id } = command else {
            continue;
        };
        let n = spawn as usize;
        if n >= spawns {
            return Err(format!(
                "reserve-id: spawn {spawn} is not one of the run's {spawns} spawns"
            ));
        }
        if id != concordia_script_protocol::spawn_id(seed, spawn) {
            return Err(format!(
                "reserve-id: {id} is not spawn {spawn}'s id for this run (spawn_id(seed, n))"
            ));
        }
        if reserved.insert(n, id).is_some() {
            return Err(format!("reserve-id: spawn {spawn} reserved twice"));
        }
    }
    Ok(reserved)
}

/// Records the `n`-th spawn, with its reserved id if it has one.
fn spawn(buffer: &mut CommandBuffer, reserved: &BTreeMap<usize, EntityId>, n: usize) -> Pending {
    match reserved.get(&n) {
        Some(id) => buffer.spawn_with(*id),
        None => buffer.spawn(),
    }
}

/// A protocol target as a command-buffer target; pending targets name earlier spawns.
fn resolve(target: crate::Target, spawned: &[Pending]) -> Result<concordia_terra::Target, String> {
    match target {
        crate::Target::Entity(id) => Ok(id.into()),
        crate::Target::Pending(n) => spawned
            .get(n as usize)
            .map(|p| (*p).into())
            .ok_or_else(|| format!("pending target {n} names no earlier spawn")),
    }
}
