# concordia-import-obj: agent guide

## Purpose
The Wavefront OBJ importer (`.obj`, through `tobj`): each object or group is a mesh, each `usemtl` material a part, `.mtl` materials one `Slab` each (through `concordia-import-model`'s shared material mapping), and the objects a prefab. Everything after parsing comes from `concordia-import-model`.

## Public entry points
- `ObjImporter` (an `concordia_assets::Importer`, name `obj`, version 2), registered by `concordia-app`'s `model_importers()`. Its `default_settings()` adds `"uvs": "generate_if_missing"` to `ModelSettings::defaults()`, and an import fills a missing or null `uvs` with it (sidecars written by version 1).

## Invariants
- Sub-asset paths: `mesh/<mesh>/<part>`, `material/<name>`, `texture/<file stem>`, the prefab at `""`. A mesh is an `o`/`g` name (faces outside any are named after the file; the same name twice is one mesh); its parts are its materials in order of first use (two `usemtl` runs of one material are one part). Names follow `unique_names`.
- Faces are triangulated as fans; corners weld by their (v, vt, vn) indices (tobj's `single_index`); points and lines are skipped (`l` statements are removed before tobj, which parses a polyline of three or more vertices as a face).
- Meters, Y-up, no transform (OBJ has no convention). V is flipped (OBJ's V points up). Missing normals are computed and a missing `uv0` is zero-filled by `finish_mesh`; a stream only some corners have is dropped with a warning. `v x y z r g b` colours become vertex colours.
- `.mtl` files and textures are read through `read_relative` only. `companions` names the `mtllib` files and `nested_companions` the textures each names (M21 cleanup of 21.1), both relative to the OBJ and only those beside it (absolute or climbing out: left to the import's warning); they are keyed, watched and copied by project imports.
- `OutlineReader` (`outline.rs`): the prefab's tree as the import names it (`outline_at` uses the file's stem), without reading the `.mtl`: each `usemtl` name stands for a defined material. Godot scenes instancing an `.obj` use it. A missing or malformed `.mtl` is a warning (its materials are the default); a missing texture is a warning (the material keeps its factor).
- MTL mapping: `Kd` and `d` are the base colour and alpha (below 1 blends), `Ns` is roughness `sqrt(2 / (Ns + 2))` (default without `Ns`), metallic is 0, `Ke` is emission (strength 1, times the emission scale), `map_Kd`/`map_Bump`/`bump`/`map_Ke` are the base colour, normal and emissive textures (options before the file name are skipped). `Ka`, `Ks`, `Ni`, `illum`, `map_d` and smoothing groups (`s`) are ignored.
- Bad input (not UTF-8, bad numbers, indices out of range, non-finite values, no faces, a parser panic) is an `AssetError::Import` starting `OBJ: `, never a panic.
- Deterministic: output order is file order; tobj's hash maps are only looked up, never iterated.
- No UV generation here: 15.2b hooks the unwrap in `mesh::build_part`, before `finish_mesh`.

## How to test
`cargo nextest run -p concordia-import-obj` (fixtures in `tests/fixtures`, plus `concordia-unwrap`'s corpus rock; the app round trip is `cargo nextest run -p concordia-app --test integration -E 'test(/^project::assets_module_imports_obj/)'`).

## Common tasks
- **Map another MTL statement**: extend `material::material` (into `concordia_import_model::MaterialValues`); add a line to `tests/fixtures/groups.mtl` and an assertion to `obj_mtl_maps_to_material`.

## Don'ts
- Don't write a material, texture or mesh-finishing path here: extend `concordia-import-model`.
- Don't iterate a `HashMap` into the output.

## References
- The Wavefront OBJ and MTL file format specifications (public documentation, Appendix B1/B2 of the Advanced Visualizer manual).
- `tobj` 4.0.5 (MIT) as the parser.
- Unreal's public import documentation for the grouping (one material slot per material). No engine code was consulted.

## Status
M15 15.2a: version 1. Version 2 in 15.2b: each part goes through `finish_part` (the UV unwrap), and `uvs` defaults to `generate_if_missing`, so an OBJ without `vt` gets a generated `uv0` (ADR-0321).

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
