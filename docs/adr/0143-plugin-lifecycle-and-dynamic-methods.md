# ADR-0143: Plugin enable and disable lifecycle, the dynamic method tier and tools/list_changed
- Status: Proposed (M6 6.0 stub, 2026-12-05; completed by 6.2b and 6.5b, accepted at the M6 gate)
- Date: 2026-12-05
- Builds on: ADR-0011 (Evolve), ADR-0046 (engine modules), ADR-0073 (role tool budgets), ADR-0082 (shared engine)

## Context
Modules, methods and MCP tools are fixed at `Engine::new`: `MethodInfo` is made of `&'static` data and `fn` pointers, and MCP advertises no `listChanged`. The shared engine serves the editor and MCP together, so a restart costs every client (decision D7).

## Decision
- **Enable is live,** which deliberately differs from Unreal's restart. Types register dynamically, methods join an owned dynamic tier in `MethodRegistry`, MCP sends `notifications/tools/list_changed`, and systems join at the next `sim.play`.
- **Disable follows Unreal:** the tools go at once, components become opaque at the next `scene.open`, and disabling is refused during play.
- `concordia.toml` edits go through `Engine::write_text`, so they are undoable and attributed.
- Plugin tools never enter a default Studio role automatically. Plugin-shipped roles are enabled by the admin and checked against the 50k budget.

## Consequences
To be completed by 6.2b and 6.5b.

## Alternatives considered
- Restart-to-apply for enabling too (Unreal): rejected, because it breaks the shared engine and the goal that an agent can use a plugin the moment it is enabled.
