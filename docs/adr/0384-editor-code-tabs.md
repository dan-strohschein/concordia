# ADR-0384: Code tabs in the editor
- Status: Accepted (the author's decisions, 2026-12-07)
- Date: 2026-12-07
- Builds on: ADR-0381 (the tabbed workspace), ADR-0383 (editor settings), ADR-0003 (scripting tiers)

## Context
The author wants a small VS Code inside the editor. Users should be able to open a game's code and text files in a central tab, read them with syntax highlighting, change them, and use Save, Undo, Redo and Close. It should cover every language the engine supports:
- Rust, for native modules and WASM guests.
- The other languages with WIT bindings: C, C++, Zig, AssemblyScript, Swift and Go.
- Slang shaders and WIT interface files.
- The text formats: RON, TOML, Markdown and JSON.

The page had no generic way to read or write a project file.

## Decision
1. **Code tabs.** Double-clicking a text file in the FileSystem dock opens it in a code tab (`code:<path>`), built on CodeMirror 6 (MIT). We rejected Monaco: it is about ten times larger and needs bundled web workers. Language packs load when a file needs them.
2. **VS Code's undo model (the author's choice).** Each tab keeps its own text and its own undo history, and a ● marks unsaved changes. While a code tab has focus, ⌘Z and ⇧⌘Z undo and redo its typing. Everywhere else they stay the engine's undo.
3. **Saving goes through the engine.**
   - `file.read {path}` returns `{text, version}`.
   - `file.write {path, text, version?, force?}` returns `{saved, version}`. It writes nothing and returns `saved: false` when the file changed on disk since `version`, unless `force` is set.
   - With a scene open, a save is one undoable document edit by the caller's actor, so the history shows who changed the file. Without a scene there is no command log, so the save goes straight to disk.
   - Only text files inside the project, and outside hidden and build folders, can be read or written, up to 2 MB.
   - Both methods are editor-only: agents edit files with their own tools.
4. **Build & Reload (the author's choice).** A code tab whose file belongs to a script module can build that module with the user's own toolchain (`script.build`). Compiler errors appear in the tab, and a successful build reloads the module.
   - The engine runs the user's `cargo` on a worker thread, never the engine thread, one build at a time, into `.concordia/build`. Results arrive on the `build` event topic.
   - This changes the scripting crate's old rule that the engine never builds: `script.reload` still never builds, and agents still build with their own tools.

## Consequences
- An agent can change a file while its tab is open. A clean tab reloads; a tab with unsaved changes asks which version to keep (18.21).
- A version is a hash of the text, so it stays the same across engine restarts.
- Language intelligence (errors as you type, completion, go to definition) is left for later.
