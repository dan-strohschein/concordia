# ADR-0142: Opaque components for missing plugins
- Status: Proposed (M6 6.0 stub, 2026-12-05; completed by 6.5a, accepted at the M6 gate)
- Date: 2026-12-05
- Builds on: ADR-0011 (Evolve), ADR-0009 (scene text format)

## Context
Today the scene reader refuses unknown components (`SceneError::UnknownComponent`). It keeps no byte spans and no schema hash. Scenes must survive a disabled or missing plugin (decision D6; M0 open question 2).

## Decision
- Plugin components are always namespaced `"<plugin-id>.<Type>"`, matching Unreal's module-scoped class paths.
- An unknown name whose prefix is a plugin id the project knows becomes an opaque component. It is kept, read-only and re-emitted byte for byte. Any other unknown name is still an error with did-you-mean.
- **No scene-format change** and no version bump. Spike S2 chooses between a generic canonical re-emit and source span slicing.

## Consequences
To be completed by 6.5a.

## Alternatives considered
- Dropping unknown components with a warning: rejected, because it loses data.
- Namespacing only on collision: rejected, because the namespace is what identifies the missing plugin.
