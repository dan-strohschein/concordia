# ADR-0144: The concordia:evolve WIT world
- Status: Proposed (M6 6.0 stub, 2026-12-05; completed by 6.4, accepted at the M6 gate)
- Date: 2026-12-05
- Builds on: ADR-0011 (Evolve), ADR-0062 (concordia:game world)

## Context
WASM plugins need a world that offers the extension points WASM can safely provide: everything in D1 except render passes and panels. It lives beside `concordia:game` and runs on the same `WasmBackend`.

## Decision
- Package `concordia:evolve`. Its shape is chosen by spike S1: (A) one world with SDK-provided defaults, or (B) a core world plus `include` worlds per extension point.
- Rule: B if its guest code is ≤ 1.2× A's and its instantiation ≤ 1.5× A's; otherwise A.

## Consequences
To be completed by 6.4.

## Alternatives considered
- Extending `concordia:game`: rejected, because it would couple gameplay modules to plugin capabilities.
