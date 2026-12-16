# ADR-0449: Data assets at run time
- Status: Proposed (M21 21.34, 2026-12-12)
- Date: 2026-12-12
- Builds on: ADR-0062 (the script protocol), ADR-0446 (reads of imported content through `queries`), M5's data documents (`.data.ron`, D7)

## Context
The Godot importer writes every script-class `.tres` (balance tables, item and enemy definitions, level data) as a `.data.ron` data document. Gameplay scripts load these with `load` and `preload` (the reference port does so at about fifty sites), but no script call could read a data document, so translations embedded the tables at build time. Unreal's answer is the data asset: a `UPrimaryDataAsset` (or `UDataTable` row) that `UAssetManager` loads by its soft object path, synchronously when the caller needs it now.

## Decision
1. **Scripts read data documents synchronously through `queries`.** WIT `queries.data(reference)` and `RunCtx::load_data` / `load_data_as::<T>` answer from a `DataService` in the play world's `QueryServices`, as 21.29's texture reads do. The assets module serves it in every play world. Content is fixed during play and a session keeps what it read, so a replay reads the same data.
2. **A reference is a soft path.** It is either the document's project path (`port/data/sword.data.ron`) or the path it was imported from (`res://items/sword.tres`, with or without the scheme). Data documents gain an optional `source`, the interchange id they were lowered from, and the first lookup by source indexes every data document in the project (Unreal's asset registry). A source two documents share is refused, naming both.
3. **One set of types.** `DataDoc`, `DataValue` and `DataObject` move to the script protocol; the assets crate re-exports them and keeps reading and writing the canonical text. Over WASM a document crosses as JSON, because its optional fields are omitted when empty. `DataDoc::decode::<T>` gives the typed view (Unreal's data asset subclass, Godot's custom `Resource` class).
4. **Godot's `load`, `preload` and `ResourceLoader.load` of a data resource map onto it** (idiom `data_resource`). Scenes, textures and meshes stay asset references.

## Consequences
- Translations stop embedding tables; tuning a `.data.ron` changes the game without rebuilding the module.
- Re-importing writes a `source` line in each data document; hand-written documents need none.
- The native tier (C ABI) and graph scripts can't read data documents yet (they have no world queries). Large tables are read and copied whole on each call: a run should read a table once and keep what it needs.
