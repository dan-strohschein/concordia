# ADR-0322: Vendoring xatlas: build flags and the libm redirect
- Status: Proposed (stub, M15 15.0 refinement, 2026-12-05; written only if the spike chooses xatlas, otherwise withdrawn)
- Date: 2026-12-05
- Builds on: ADR-0180 (native libraries: vendored unmodified, threading off), the `manifold-sys` and `meshopt-sys` pattern

## Context
xatlas (MIT) is C++, and calls the platform's `sinf`, `cosf`, `atan2f` and others, whose results can differ between C libraries. That would break the cross-platform determinism contract (ADR-0320).

## Decision
To be completed from the spike:
- the vendored commit and `VENDOR.md`;
- `-O2` and `-ffp-contract=off`;
- the `XA_MULTITHREADED` setting;
- a forced-include header that sends the platform maths to Rust `libm` exports, without editing upstream;
- bindings checked against a header BLAKE3.

## Consequences
To be completed.
