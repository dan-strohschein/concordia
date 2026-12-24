# concordia-platform: agent guide

## Purpose
OS integration behind engine-owned types: one winit window reporting `WindowEvent`s, and a debounced, glob-filtered file watcher.

## Public entry points
- `run_window(&WindowDesc, RunOptions, &mut dyn WindowApp)`, `WindowApp`, `Flow`, `WindowEvent`, `WindowDesc` (reflected; `[window]` in `concordia.toml`)
- `FileWatcher` (`new(root, debounce, ignores)`, `recv_timeout`, `try_iter`), `FileChanged`, `ChangeKind`, `FileWatcher::DEFAULT_IGNORES`
- `key_from_winit`, `mouse_button_from_winit`, `scroll_from_winit` (`SCROLL_LINE_PX`)
- `Gamepads` (gilrs; `new`, `available`, `poll`), `gamepad_input`, `button_input`, `trigger_input`, `axis_input`, `gamepad_button_from_gilrs`, `gamepad_axis_from_gilrs`; `GAMEPAD_POLL` (M21 21.7)
- `RunOptions { exit_after, stop }`: a timer, or a flag another thread sets (polled every `STOP_POLL`)
- `NativeView::{AppKit, Xlib, Xcb, Wayland}` and `NativeView::from_raw(window, display)` (M4 4.1v(b)): what `WindowEvent::Opened` carries for attaching a GPU surface

## Invariants
- On macOS the window event loop owns the main thread; call `run_window` from `main`'s thread only. Simulation and rendering run on other threads.
- winit types never leave this crate's API (except the conversion helpers).
- File changes are judged by modification time and size, not OS event kinds, so each OS gives the same result and replayed or spurious events produce nothing. Ignore globs like `target/**` also cover the directory itself.
- Key repeats are dropped; pointer positions are logical pixels.
- Gamepads (21.7): `run_window` opens gilrs (without its default filters, so its dead zone never stacks on the bindings') and polls it each loop turn, waking every `GAMEPAD_POLL` (4 ms) while a backend is open. Events arrive as `WindowEvent::Input` with gilrs's gamepad id; analog triggers (`LeftTrigger2`/`RightTrigger2`) become trigger axes, bumpers are shoulders, hat d-pads become d-pad buttons; values are clamped into the layout's range (NaN rests). A disconnect sends `GamepadDisconnected`; connects only log. No backend (unsupported platform, no permissions) logs one warning and reports nothing; headless runs never open it.
- Building on Linux needs `libudev-dev` (through `pkg-config`) for gilrs's `libudev-sys`; CI installs it beside `libasound2-dev`.
- `WindowEvent::Closing` is sent once, from winit's `exiting`, while the window still exists, on every exit path (close, `Flow::Exit`, the timer, the stop flag): apps release surfaces then, since an X11 or Wayland window dies with the event loop.
- `Scroll` is always in lines: a trackpad's pixels are divided by `SCROLL_LINE_PX` (20 logical px), so `ui_scroll` means the same from a wheel or a trackpad and replays are unchanged.

## How to test
`cargo nextest run -p concordia-platform`

## Common tasks
- **Watch a new folder type:** pass it to `FileWatcher::new`; add ignore globs rather than filtering downstream.

## Don'ts
- Don't run `run_window` off the main thread (macOS aborts).
- Don't trust `notify` event kinds for create/modify/remove decisions.

## References
- winit 0.30 `ApplicationHandler` documentation; notify / notify-debouncer-full documentation; gilrs 0.11 documentation (MIT/Apache-2.0).
- M21 21.60 (ADR-0495): `magnify_from_winit` turns winit's `WindowEvent::PinchGesture` delta into `InputEvent::Magnify { factor: 1 + delta }` (winit 0.30 docs; Godot's `InputEventMagnifyGesture.factor`).
- M21 21.109 (ADR-0544): winit key repeats become `InputEvent::Key { echo: true }`; `WindowApp::cursor_mode`/`idle` and `apply_cursor_mode` (visibility, then the grab; a lock the platform lacks falls back to confining). winit 0.30 docs (`KeyEvent.repeat`, `Window::set_cursor_visible`, `set_cursor_grab`, `CursorGrabMode`); Godot's `Input.mouse_mode` class reference.

## Status
M1 phase 1.1. M2 phase 2.7b.2: `CursorIcon` (`cursor_to_winit`) and `WindowApp::cursor`, which the runner applies after every event; `PageUp`, `PageDown`, `Home` and `End` map to engine keys. M2 phase 2.7b.3: key presses also become typed text (`text_from_key`, `Modifiers`, `insert`): editing keys and Ctrl/Cmd shortcuts are `Edit` commands (repeats kept), other keys insert the OS's text; the runner tracks modifiers. M3 phase 3.0b: trackpad pixels arrive as lines (`scroll_from_winit`, `tests/scroll.rs`); `RunOptions::stop` lets the latency bench close the window when it is done. M4 4.1v(b): `NativeView` becomes an enum with Xlib, XCB and Wayland handles (`tests/window.rs`); `WindowEvent::Closing`. M21 21.7: gamepads through gilrs (`gamepad.rs`, `tests/gamepad.rs`). M21 21.77: `[`, `]`, `\` and keypad Enter map to engine keys; keypad Enter edits as Enter.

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
