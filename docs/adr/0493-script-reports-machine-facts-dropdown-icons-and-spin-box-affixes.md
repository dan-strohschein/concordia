# ADR-0493: Script report files, play-view captures, machine facts, dropdown icons and spin-box affixes
- Status: Proposed (M21 21.58, 2026-12-16)
- Date: 2026-12-16
- Builds on: ADR-0445 (save games, user settings and the user folder), ADR-0452 (the wall-clock date for scripts), ADR-0060 (the in-game UI), ADR-0489 (Godot binary resources), 21.42 (assets named only by path)

## Context
The reference port's items translator hit four gaps in round 18 (PORTING.md gaps 91–93, and a mesh resource named only by a script):
- A bug-report script makes a folder, writes an info file, saves a screenshot, copies the save file and the logs into the folder, and records the OS, CPU and GPU. Gameplay code can't touch files (ADR-0445 gives it save slots only) and has no machine facts.
- A dropdown's items carry icons (Godot's `OptionButton.set_item_icon`).
- A spin box shows a suffix (Godot's `SpinBox.suffix = "%"`).
- A script preloads a `.res` mesh. 21.42 imports script-named textures and fonts, not meshes, so `ctx.asset_ref` finds nothing.

Unreal has each of these. `FPaths::ProjectSavedDir` and `FPlatformProcess::UserDir` name a per-user folder. `IPlatformFile` and `FFileHelper::SaveStringToFile` write it. `FScreenshotRequest::RequestScreenshot` saves the view. `FPlatformMisc::GetOSVersions`, `GetCPUBrand` and `GetPrimaryGPUBrand` give the machine facts. `UComboBoxString`'s `OnGenerateWidget` builds item widgets with images. `SSpinBox` takes a unit type interface (`TNumericUnitTypeInterface`, `EUnit::Percent`).

## Decision
1. **Scripts write only under the user folder's `reports/`.**
   - Report writes are a new save op, `SaveOp::Report(ReportOp)`, with four variants: `MakeDir`, `Write` (text or bytes, at most 16 MiB), `Copy` (from any user-folder file into `reports/`) and `Capture`. They travel like every save command: codec tag 3 under the save command, WIT `save.report-dir`, `report-write`, `report-copy` and `report-capture`.
   - Paths are relative to the user folder and `/`-separated, at most 256 characters and 8 levels deep. Each part passes the slot-name check. `..`, `.`, absolute paths, drive letters and backslashes are refused, and so is any write outside `reports/`. Errors name the path and the rule.
   - `SaveStore::apply_report` writes atomically, makes the folders it needs and never follows a link. `PlaySaves` writes nothing in a replay.
2. **Reads answer from the save cache.**
   - `SaveCache.files` (`UserFiles`) holds the user folder's absolute path and every file and folder in it by relative path. It lists at most 4096 entries, to 8 levels, skipping dot files and links. It is read with the snapshot (so a replay sees the recorded listing) and changed by each report op at once.
   - `ctx.list_user_dir`, `user_file_exists` and `user_folder` read it (`IterateDirectory`, `FileExists`, `UserDir`). A copy from a file the listing lacks fails at once.
3. **A capture is rendered by the composition root.**
   - `PlaySaves` queues a `Capture` as `PendingCaptures` on the play world.
   - The app's `ReportsModule` drains the queue after each simulation advance. It renders the play world's view with its UI at the native viewport's last size (1280×720 without one) through the render module's `capture.screenshot` path (`capture_view_png`), then writes the PNG with `SaveStore::write_report`.
   - Nothing is captured headless or in a replay. The pixels are not handed to the script.
4. **Machine facts are seeded once per session and logged.** This follows the wall clock of ADR-0452: wall clock and machine facts now share one generic `seed_logged`.
   - `MachineFacts` holds the OS name, OS version, CPU brand and GPU name. On the first tick, `scripts.wall_clock` probes them: the OS and CPU through `concordia_core::machine` (`/etc/os-release`, `/proc/cpuinfo`, `sw_vers`, `sysctl`, `PROCESSOR_IDENTIFIER`), the GPU from `MachineGpu`. The `ReportsModule` inserts `MachineGpu` at play start from the render thread's device (`gpu_name`).
   - The facts are logged as `machine.facts`. A replay reads the log. Level travel carries them.
   - Scripts read them with `ctx.machine_facts()` (WIT `queries.machine`).
   - `concordia-perf`'s host probe now reads the OS through the same module.
5. **Dropdown options may carry icons.**
   - `UiDropdown.icons: Vec<Option<AssetRef>>` runs parallel to `options`. Missing or `None` means no icon, and more icons than options is an error.
   - An icon is drawn square left of the option's text: line-height on the face, the row height less its padding in the list. Icons widen the widget by a line height plus `ICON_GAP`. An icon that isn't loaded draws nothing.
6. **Spin boxes have a display prefix and suffix.**
   - `UiSpinBox.prefix` and `suffix` are display only, at most 32 characters with no control characters. The value stays numeric.
   - Typed text is read with or without them (`UiSpinBox::parse`). `UiSpinBox` is no longer `Copy`.
7. **Interchange 1.45** adds `IxUiWidget::Dropdown` (options, selection, icons) and `IxUiWidget::SpinBox` (value, range, step, prefix, suffix).
   - Godot's `OptionButton` (`popup/item_<n>/text` and `icon`, `selected`) and `SpinBox` (`min_value`, `max_value`, `step`, `value`, `prefix`, `suffix`) scene nodes map onto them. A spin box lowers with the `UiTextBox` that shows it.
8. **Mesh resources a script names are imported.** An `ArrayMesh` or primitive mesh saved as `.tres` or binary `.res` that a script names in a literal path is mapped as a data mesh under its own path, so `asset_ref` resolves it. It is reported Info naming the script. Its surfaces' own materials aren't carried: the node a script makes picks its material.

## Consequences
- The bug-report script ports through `make_report_dir`, `write_report_text`, `capture_screenshot`, `copy_user_file`, `list_user_dir` and `machine_facts`. The Desktop isn't reachable by design: the player is shown `user_folder()` joined with the report path.
- The godot-api translate map maps `DirAccess.make_dir_recursive_absolute`, `copy_absolute`, `get_files_at`, `FileAccess.store_string`, `OS.get_name`, `get_version`, `get_processor_name`, `get_system_dir`, `get_user_data_dir`, `RenderingServer.get_video_adapter_name`, `ViewportTexture.get_image` and `Image.save_png` (for screenshots), `OptionButton.set_item_icon` and `add_icon_item`, and `SpinBox.suffix` and `prefix`.
- Open:
  - No delete or rename of report files.
  - Capture size and format are fixed: the viewport's size, PNG.
  - A script-named mesh resource's surface materials are not imported with it.
  - Godot's `OptionButton` item ids, separators and disabled items are not kept.

## References
Epic's public docs: `FPaths::ProjectSavedDir`, `FPlatformProcess::UserDir`, `IPlatformFile` (`CreateDirectoryTree`, `CopyFile`, `IterateDirectory`, `FileExists`), `FFileHelper::SaveStringToFile` and `SaveArrayToFile`, `FScreenshotRequest::RequestScreenshot`, `FPlatformMisc::GetOSVersions`, `GetCPUBrand` and `GetPrimaryGPUBrand`, `UComboBoxString` (`OnGenerateWidgetEvent`), and `SSpinBox` with `TNumericUnitTypeInterface` (`EUnit`). Godot's class reference: `DirAccess`, `FileAccess`, `OS` (`get_name`, `get_version`, `get_processor_name`, `get_system_dir`, `get_user_data_dir`), `RenderingServer.get_video_adapter_name`, `Viewport.get_texture`, `Image.save_png`, `OptionButton` and `SpinBox`. The freedesktop `os-release` specification and the Linux `/proc/cpuinfo` format. No engine source was read.
