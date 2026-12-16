# ADR-0489: Godot binary resources (`.res`) read into the text resource model
- Status: Proposed (M21 21.54, 2026-12-16)
- Date: 2026-12-16
- Builds on: M5 5.2 (the Godot text readers and `ResourceDocument`), M21 21.4 (`ArrayMesh` surfaces), M21 21.47 (particle draw-pass meshes)

## Context
The Godot importer reads only text resources (`.tres`). Godot also saves resources in its binary format (`.res`, magic `RSRC`): imported animations, `ArrayMesh`es saved from the editor, and some materials. The reference port has 107 `.res` files: 76 `Animation`s and 31 `ArrayMesh`es. Each one was dropped or approximated wherever it was used. For example, a `MeshInstance3D` drawing a binary mesh drew nothing, and a particle draw pass with a binary mesh drew sprites.

The author approved a clean-room exception on 2026-12-15: the binary layout may be learned from Godot's MIT-licensed source (`core/io/resource_format_binary.cpp`, `core/io/resource_uid.cpp`, `core/io/file_access.cpp`). Unreal source stays off limits.

## Decision
1. **A new front end, the same model.** `binary::parse_binary` turns a `.res` into the `TextDocument` sections a `.tres` holds:
   - a `[gd_resource]` header with `type`, `uid`, `script_class` and `format=3`;
   - one `[ext_resource]` per external resource, with `id` set to its index + 1;
   - one `[sub_resource]` per internal resource except the last, keeping its `local://` id;
   - a `[resource]` section for the main (last) resource.

   `ResourceDocument::from_text` then applies the same checks (duplicate ids, references declared before use) and builds the same model. Every `.tres` consumer, including meshes, materials, animations, particle draw passes, shapes and data resources, reads `.res` files unchanged. No consumer gains a binary branch.
2. **`ResourceDocument::from_bytes`** chooses the front end by magic: `RSRC`/`RSCC` is binary, anything else is UTF-8 text. The project reader parses `.tres` and `.res` alike into `MapContext.resources`. The uid scan reads binary headers, so `uid://` references to `.res` files resolve.
3. **What is read.**
   - The header: endianness, the `real_t`-is-double flag, engine and format versions up to 6, the main type, flags, the uid and the script class.
   - The string table.
   - External resources (type, path, uid), and old inline external references.
   - Internal resources: both named (`local://id`) and indexed ids.
   - Every Variant tag Godot 4 writes. Variants carry no element types, so typed arrays read as plain `Array`s.
   - Import metadata is skipped. It sits at its own offset and only imported resources carry it.
   - Godot's numeric uids are spelled as `uid://` text (`Uid::from_id`, base 34).
4. **Refusals are errors, never panics.** Every read is bounds-checked. Counts that the rest of the file cannot hold are refused before anything is allocated, and nesting is capped at the text parser's `MAX_DEPTH`. Big-endian files, compressed (`RSCC`) files, newer format versions and unknown variant tags each return a `ParseErrorKind::Binary` error that says why. The importer reports the file as it reports a `.tres` that fails to parse.

## Consequences
- The port's 31 binary meshes draw on `MeshInstance3D`s and as particle draw passes, and its 76 binary animations are available to the animation mappers, like their `.tres` equivalents.
- Open:
  - Compressed `.res` (`RSCC`, `FileAccessCompressed` blocks) is not read. The reference port has none.
  - Big-endian `.res` is not read. Godot writes it only on request, and its packed arrays keep the writer's native byte order.
  - Binary packed scenes (`.scn`) are not read. A `PackedScene`'s `_bundled` dictionary is a different model from a scene's `[node]` sections.
