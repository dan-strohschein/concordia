# ADR-0140: Extension-point API versioning and stability
- Status: Proposed (M6 6.0 stub, 2026-12-05; completed by 6.2b, accepted at the M6 gate)
- Date: 2026-12-05
- Builds on: ADR-0011 (Evolve), ADR-0061 (native ABI), ADR-0062 (script protocol)

## Context
Plugins register components, systems, Engine API methods, importers, gen providers and Studio roles and skills (decision D1 of M6's refinement). Native dylibs cannot share Rust types across the C ABI, so registration must be data: descriptors plus a dispatch table.

## Decision
- `evolve_api` is a semver version that each manifest declares as a range. Adding an extension point is a minor bump, and changing or removing one is a major bump, after a deprecation window of one minor release.
- `concordia-evolve-api`'s `Plugin` trait and `Registrar` build a `PluginDesc` (extending `concordia-script-protocol`'s `ModuleDesc`). The descriptor crosses the native ABI (`ModuleV2` = V1 plus `call`) and the WIT world in the same shape.
- `editor` panels and render passes are reserved names. M6 refuses them with an actionable error (deferred to the backlog).
- Plugin names are namespaced: methods `<id-last-segment>.<verb>`, components `<plugin-id>.<Type>`.

## Consequences
To be completed by 6.2b.

## Alternatives considered
- Rust trait objects across a dylib boundary: rejected, because Rust has no stable ABI.
- A version per extension point: rejected as too many axes for plugin authors.
