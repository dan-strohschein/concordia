# concordia-interchange: agent guide

## Purpose
The engine-neutral import model (interchange v1, ADR-0120): every source format (Godot, Unreal, later Unity) reads into an `IxDocument`, which is normalized to engine space, lowered (pure) to an `ImportPlan`, and applied as one attributed transaction with an import report and a provenance sidecar.

## Public entry points
- `IxDocument` (`model/`): the wire model; `from_json`, `from_ron`, `to_json`, `to_ron` (`load.rs`).
- `normalize` (`normalize.rs`): one basis change to right-handed, +Y up, metres.
- `lower(doc, &LowerOptions) -> ImportPlan` (`lower/`): flattening, materials, lights, physics, report, provenance; `lower/world/` (1.2) lowers navigation, UI and themes, audio and buses, particles, the environment and data documents.
- `apply(engine, ctx, &plan)` (`apply.rs`): one transaction; `plan_ops` gives the ops.
- `ImportReport`, `ReportEntry`, `entry_key` (`report.rs`); `ImportProvenance` (`provenance.rs`).
- `IxFormat` (`format.rs`): the trait source formats implement; `ImportModule` (`module.rs`): `import.scan`, `import.run`, `import.report`.
- `testing::assert_no_silent_drop`: for every importer's test suite.
- `UnitWriter` (`units.rs`): writes a script's translation unit (`port/units/<id>.unit.ron`); `StubUnits` until `concordia-translate` (5.7) registers its own with `ImportModule::with_units`. `ImportPlan::add_units` plans them.

## Invariants
- **No silent drops.** Every source component and material is mapped or has a report entry (`coverage`); every dropped component's raw value is in provenance under its report key.
- **Scenes only hold registered components.** Unmapped data goes to `import-provenance.ron`, never into scenes.
- **Determinism.** Same document and destination give byte-identical files: ids are UUIDv5 (ADR-0121), lists are sorted, RON is canonical. Re-import of an unchanged source commits nothing.
- **Units are written once.** A unit file that exists is never overwritten (`PlannedContent::TextIfAbsent`), so translation progress survives re-import.
- **Instance origins** (`IxNode.instance_of`, since 1.1): a format that flattens its own instances lists them on each node; lowering appends them to the record's `instance_of` after its prefab instances.
- **World systems (1.2)** lower onto their engine crates and every output reads back through its own loader: `NavVolume`/`NavArea`/`NavAgent` → `concordia-nav` (a volume dearer than 1 also gets a cost `NavArea`; agents get no target); `Ui` → `UiNode`/`UiRoot`/widgets/`UiStyle`, and `UiThemed` when the nearest theme up the chain styles the element's class; `AudioSource` → `AudioEmitter` + a generated `audio/<clip>.cue.ron`; `Particles` → `VfxEffect` + a generated `vfx/<node>.vfx.ron` of Sparx built-ins; `Environment` → `Fog` and `Environment` (unitless sky energy × `UNITLESS_LUX`/π nits); `audio_buses` → `audio/default_bus_layout.buses.ron`; `ui_themes` → `ui/<name>.theme.ron`; `data` → `data/<name>.data.ron`. Generated documents with the same text are written once (`Ctx::generate`).
- **Character bodies** lower to a `CharacterController` sized from their Y capsule collider (feet at the origin; another offset is `Approximated`); without one it's `NeedsAgent`.
- **`lower` is pure**; only `apply` touches the project, through `concordia-command` with an actor.
- **Versioning policy:** `schema_version` is `major.minor`. Minors are additive (new optional fields, new enum variants only with a new minor): a newer minor's unknown fields become `Info` entries; at the current minor they are errors; another major is `UnsupportedVersion`. A major bump needs a migration and a v1 fixture. Bump `CURRENT_MINOR` with each additive change and regenerate the schema.
- **Report format:** `import-report.ron` = `{schema_version, importer, source, summary, entries}`; an entry has `key` (16 hex, BLAKE3 of a versioned tag + category + source ref + feature; never changes without a decision), `severity` (`Info | Approximated | Dropped | NeedsAgent | Blocked`), `category`, `source_ref {file, object, property_path}`, `feature`, `message`, optional `fallback_applied` and `agent_hint {tool, args}`. Entries sort by source ref, category, feature, severity, message.

## How to test
`cargo nextest run -p concordia-interchange`

## Common tasks
- **Add a source format:** implement `IxFormat` in its own crate, add it to `concordia_app::import_formats()`; it shows up in `import.*` and `concordia import <format> <dir>`.
- **Map a new component kind:** add the `IxComponent` variant (new minor), lower it in `lower/entity.rs`, report what approximates, add a test using `assert_no_silent_drop`, then regenerate the schema: `CONCORDIA_WRITE_SCHEMA=1 cargo nextest run -p concordia-interchange -E 'test(ix_schema_json_matches_snapshot)'`.
- **Change units or conversion constants:** keep them in one place (`lower/light.rs`, `normalize.rs`) and report every approximation.

## Don'ts
- Don't hand-edit `schema/interchange-v1.schema.json`.
- Don't write files outside `apply`, and don't let the asset database rewrite a sidecar after the commit (undo would conflict): `apply` stages assets under `.concordia/import-staging/` first.
- Don't add engine-specific fields to the model; use `IxComponent::Unknown` and report it.
- Never copy reference-port names, paths or content into tests or fixtures.

## References
- glTF 2.0 specification (Khronos, CC-BY 4.0): PBR metallic-roughness inputs, alpha modes, `KHR_materials_clearcoat`, `KHR_texture_transform`, `KHR_lights_punctual` units.
- RFC 4122 / RFC 9562: UUIDv5 name-based ids.
- Godot 4 class reference (stable 4.7) for the world types the 1.2 model generalises, and Unreal's public docs for their counterparts (NavMeshBoundsVolume, UMG anchors, Sound Cues, Niagara, Exponential Height Fog, Data Assets). No engine source.
- Unreal Engine public documentation: "Coordinate System and Spaces" (left-handed, Z up, centimetres) and "Physical Lighting Units". No engine source.
- Unity manual (public): left-handed, Y up, metres. Godot 4 documentation: right-handed, Y up, -Z forward, metres.
- JSON Pointer, RFC 6901 (unknown-field paths).

## Status
M5 step 5.1 (interchange v1 core); 5.6 (1.2: world systems). Godot and Unreal formats land in 5.4 and 5.11; Texture slots' UV sets and transforms are written to the slab's slot UVs since 5.0 (`lower::assets::slot_uv`); a set past 1 or a non-finite transform falls back to set 0 or the identity, reported `Approximated` (`uv_set`, `uv_transform`).

## Engineering rules
These apply to every change, by humans and agents alike.
1. **TDD on every phase.** Write the tests first, see them fail, implement, then refactor.
2. **SOLID.** Depend on abstractions at crate boundaries; extend through traits rather than by editing callers.
3. **No duplicate functionality.** Before writing any implementation, search for existing functionality (grep, `cargo doc`, crate `AGENTS.md` files). Extend or refactor what exists; never write a parallel version.
4. **Single responsibility at every level:** function, type, module and crate.
5. **Small functions** that do one thing.
6. **Validate parameters.** Every function checks its inputs:
   - Rust: encode invariants in types (newtypes, enums, `NonZero*`); validate at boundaries and return `Result` with a descriptive error; use `debug_assert!` for internal invariants. Public APIs never panic on bad input.
   - TypeScript: strict types, plus runtime validation at API and IPC boundaries.
7. **Short comments.** One-line doc comments on public items; no essays, and no comments that restate the code.
8. **Idiomatic code.**
   - Rust: follow the Rust API Guidelines and keep it clippy-clean; `thiserror` in libraries, `anyhow` only in binaries and tests.
   - Editor UI: idiomatic React and TypeScript, with function components, hooks, strict mode, ESLint and Prettier.
