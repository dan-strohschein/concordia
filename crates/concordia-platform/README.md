# concordia-platform

Windowing and gamepads for Concordia, wrapping winit and gilrs behind engine-owned events (file watching is `concordia-watch`). Apps can ask the window for a cursor shape (arrow, pointer, text), and key presses also arrive as typed text for text fields. Scrolling arrives in lines, whether it comes from a mouse wheel or a trackpad.

See `AGENTS.md` for invariants, tests and references.
