# ADR-0447: Gameplay subsystems and reading other entities
- Status: Proposed (M21 21.32, 2026-12-12)
- Date: 2026-12-12
- Builds on: ADR-0062 (the script protocol), ADR-0063 (determinism and the schedule), ADR-0069 (signals), ADR-0445 (the save cache read from the batch)

## Context
A script processor saw only its own batch: the entities its query matched. Game code reads shared state from everywhere. Godot reads its autoloads by name from any script (`GameState.score`, `get_node("/root/GameState")`, `Engine.get_singleton`). Unreal reaches a subsystem from any actor with `GetSubsystem<T>()` (`UGameInstanceSubsystem`, which lives for the whole game, and `UWorldSubsystem`, which lives with one world), and it reads `AGameStateBase` and other actors' public state directly. Translators had to push values in by signal and keep mirrored copies, which is fragile. Only the save cache (ADR-0445) could be read beside the batch, and it was a special case.

Any answer must keep the engine's rules. Every run is deterministic at any thread count. Every world change goes through a command or a declared write, with an actor. The WASM, native and in-process backends carry the same protocol, and the native ABI has no callback during a run.

## Decision
1. **A subsystem is a singleton entity holding a component.** A module declares a component it owns as a subsystem in `ModuleDesc.subsystems` (`SubsystemDesc { component, scope }`). The host marks the component's registration with its `SubsystemScope` as type data, so every module's processors see the declaration. A native engine module does the same through `declare_subsystem`. The type must build from its default.
   - It is an entity, not a resource: script types are dynamic and registered by name, while Terra resources are Rust types. As an entity the state is hashed, replayed and migrated on reload like any component. The editor and MCP can read it, and the subsystem's own processor can query it and receive signals on it.
   - When play starts, the scripts module gives every subsystem exactly one entity (`spawn_subsystems`). If the scene authored one, it is kept; a world subsystem's first value can be authored this way. A missing one is spawned with the type's default and a stable, name-based id (`subsystem_id`). Two holders are an error.
   - **Scopes:** `World` is Unreal's `UWorldSubsystem`, and `GameInstance` is `UGameInstanceSubsystem` and Godot's autoloads. Today one play session has one world, so both live for the session. The scope is recorded now so that scene switching (an open gap) can carry game-instance subsystems across a level change and reset world ones.
2. **Side columns, declared by access name.** A processor names what it reads beside its query in its existing `reads` and `writes` lists:
   - `subsystem:<component>`: the subsystem's one row, read or written.
   - `lookup:<component>`: every entity's value of a component, by id. This is read only.
   - `SaveCache`: the save cache of ADR-0445.

   The protocol parses these names in one place (`Access::parse`). Validation refuses a lookup in `writes` and any side name in `with` or `without`. The host fetches each side column when the processor runs (`View::batch` with a one-component query). It sends the column in the batch as a `Column` named by its access name, holding a row count, the rows' entity ids and one wire column (`pack_rows`). Nothing changes in the WIT world, the native ABI or the codec. All three backends carry the columns unchanged, as they do the save cache. A processor that declares only side columns gets no query rows.
3. **Scheduled like the processor's own columns.** A side read is declared to Terra as `reads_named(component)`, and a subsystem write as `writes_named(component)`. The scheduler therefore orders a subsystem's writers and readers in each phase: explicit `after` and `before` first, then plan order. A side column holds what every processor ordered before it has written. This is deterministic at any thread count and is never a live alias: the column is a copy made when the run starts.
4. **Writes.** Three ways, all through the engine's existing rules:
   - A processor that declared `writes_subsystem` sets the value (`RunCtx::set_subsystem`). The host checks the write and applies it to the singleton as the run applies, like a column write. Later processors in the phase see it, and its own later reads in the run see it too.
   - Any processor can raise a signal on the subsystem's entity (`subsystem_id`). Signals are delivered on the next tick to the subsystem's own processor. This is how Godot autoload method calls translate.
   - Any processor can record commands on the subsystem's entity. These apply at the end of the phase.

   Other entities are changed through commands or signals, never through a lookup.
5. **The guest SDK.** `ProcessorBuilder::{reads_subsystem, writes_subsystem, looks_up}` declare the access. `RunCtx::{subsystem, subsystem_id, set_subsystem}` read and write a subsystem, and `RunCtx::{lookup, find_component}` read other entities. `Lookup<T>` offers `get`, `contains`, `ids` and `len`; it indexes the ids once and decodes rows on demand.
6. **The WIT binding.** The WIT `module-desc` record has no subsystem field, and both the gameplay world and Evolve's plugin world share it. The binding therefore carries subsystems as reserved traits named `concordia:subsystem`, one per scope, with the scope in `docs`. The guest's `describe` adds them, and the host's conversion takes them out again (`subsystems_as_traits`, `split_subsystem_traits`). Native modules send the field in their JSON description, and an older description without it still parses.
7. **Verification plumbing.** The Engine API method `script.signal` raises a script signal into the play world. It targets an entity or a subsystem by name. This is Unreal's `CallFunctionByNameWithArguments` idea, and it is how an agent pokes a running game. A dynamic (script) type built from JSON now takes its declared defaults for missing fields, so `entity.spawn` with a script component and a partial value works.
8. **Reloads** may not change a module's subsystems, just as they may not change its processors.

## Consequences
- Godot's autoloads translate one for one. An autoload becomes a game-instance subsystem. Readers declare `reads_subsystem` and read it at once. Writers either declare `writes_subsystem` or send a signal to it. `get_node(path).field` on another node becomes a lookup.
- Every declaring processor copies the side column on every run. A subsystem is one row and cheap. A lookup copies every entity's value of the component, which is fine for gameplay counts (thousands). Very large lookups would want per-id filtering (an open item).
- A side read sees the state as of its run, not the start of the tick. Within a phase, the order between a writer and a reader is the plan order unless `after` or `before` pins it. Translators should pin it where Godot's call order matters.
- `SaveCache` now goes through the same access parser. Its storage stays a resource, because it is not a component.

## Alternatives considered
- **A Terra resource per subsystem.** Resources are Rust types keyed by `TypeId`, but script types are dynamic. Resources would also need their own hashing, replay, reload migration and editor access, all of which entities already have.
- **Host callbacks during a run** (`get-component(id, name)`). The native ABI has no callback. A callback during a parallel wave would see other processors' writes by timing unless every component were snapshotted at the start of the tick.
- **Tick-start snapshots of every component** (as 21.27's world queries are as of the last physics step). This is deterministic but copies the whole world every tick. Declared side reads copy only what a processor asked for and let the scheduler order it.
- **Joining the subsystem into the processor's query.** A query matches entities that hold every fetched component, so a processor iterating enemies could never also see the singleton.
- **A new field in the WIT `module-desc` record.** This would break every built guest and Evolve's plugin world for one optional list. The reserved trait is internal to the binding and needs no new import.

## References
- Epic's public documentation: "Programming Subsystems" (`UEngineSubsystem`, `UGameInstanceSubsystem`, `UWorldSubsystem`, `ULocalPlayerSubsystem`, `GetSubsystem<T>()`), `AGameStateBase`, `UGameInstance`, and `CallFunctionByNameWithArguments` / console commands.
- Godot's documentation: "Singletons (Autoload)", the `Engine` class reference (`get_singleton`, `has_singleton`) and the scene tree's `/root` paths.

No engine source was read.
