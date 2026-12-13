# ADR-0451: An asset registry for gameplay scripts
- Status: Proposed (M21 21.36, 2026-12-12)
- Date: 2026-12-12
- Builds on: ADR-0449 (data assets at run time), ADR-0446 (reads of imported content through `queries`), ADR-0120 (interchange v1)

## Context
Translating the reference port's scripts showed five gaps in how scripts reach imported content. A `res://` path did not always find its document (older imports wrote no `source`, so translations matched file names, and the import renames documents that share a stem). Scripts could not list a folder of resources (`DirAccess` and `ResourceLoader` over `res://`, 8 callers). `DataDoc::to_json` dropped a sub-resource's class, so differently typed sub-resources such as a skill's delivery and effects could not be told apart (35 sites). A `.tres` that only another resource linked to, such as a status effect's overlay material, had no data document. The game's own text formats (quests, dialogue, read with `FileAccess`) were not imported, and scripts could not read project files at all.

Unreal solves these with the Asset Registry. Each asset has a soft object path and a class (`FAssetData`). `IAssetRegistry::GetAssetsByPath` and `GetAssetsByClass` list assets by folder, recursively if asked, and by class. Instanced sub-objects keep their class. `FFileHelper::LoadFileToString` reads non-asset content files shipped with the project.

## Decision
1. **Each import writes `asset-registry.ron`** under its destination. The file records each source file and what the import made of it: `source` (the interchange id), `path` (the project file) and `class` (a data document's type, `Scene`, `Prefab`, `Material`, `Text`, or an asset kind). Sub-objects (ids with `::` or `#`) are left out, so listing a source folder lists files. A data document's own `source` line (ADR-0449) stays. The run-time registry is the union of every registry file and every document's `source`, so hand-written documents and older imports still resolve.
2. **A soft path resolves exactly.** `load_data` keeps only registry entries for `.data.ron` files whose source key matches the reference (the source without its schemes), and two such entries are refused, naming both. The file name never decides.
3. **Listing.** `WorldQuery::assets(AssetQuery { path, recursive, class })`, WIT `queries.list-assets`, and `RunCtx::list_assets` return registry entries sorted by source. An entry offers `file_name()` (what Godot lists) and `res_path()`. A source can have more than one entry: a `.tres` may be both a material and a data document.
4. **Sub-resource classes.** In the JSON form, a nested object carries its class under the reserved key `"$class"` (`CLASS_KEY`). A `#[serde(tag = "$class")]` enum then decodes differently typed sub-resources. `validate` refuses an object field named `$class`. The document's own type stays in `type`.
5. **Linked resources.** The Godot importer follows `ExtResource` links from script-class data resources, transitively. Each `.tres` it reaches becomes a data document typed by its script class or its Godot type. Unlinked resources without a script class are not data documents.
6. **Text assets.** Interchange 1.32 adds `IxAssetKind::Text`: a file copied as is to `<dest>/assets/<path>` with no sidecar and no importer. The Godot importer imports a file whose extension no engine or asset importer owns when a `.gd` script's `"res://…"` literal names it, or names a folder holding it (the root aside), or when an export preset's `include_filter` matches it. The file must be UTF-8 and at most 16 MiB; a named file that is not is reported as Dropped. `WorldQuery::text`, WIT `queries.text` and `RunCtx::load_text` read a text asset by its source path or its project path. Reads are sandboxed to project content: relative paths only, no `..`, no hidden folder (the engine's `.concordia`), no link leaving the project, and the same size cap. A session keeps what it read, so a replay reads the same.

## Consequences
- Translations of `DirAccess`, `ResourceLoader.list_directory`/`exists` and `FileAccess` reads of `res://` files map onto `list_assets` and `load_text` (idioms `list_res_folder` and `project_text`).
- The registry is built on the first lookup by scanning the project once per play session; huge projects pay that once.
- Text assets are read-only; writing project content stays editor work. Scripts still write `user://` through saves (ADR-0445).
- Linked materials also become data documents (their parameters as fields), beside their material files.
- The native tier and graph scripts do not see the registry yet, because they have no world queries.
