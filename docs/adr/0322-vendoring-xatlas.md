# ADR-0322: Vendoring xatlas: build flags and the libm redirect
- Status: Withdrawn (2026-12-05: the author chose our own unwrapper over xatlas after the 15.0 spike; see ADR-0320)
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

## Withdrawn
The 15.0 spike measured both. On 2026-12-05 the author chose our own Rust unwrapper (`concordia-unwrap`, ADR-0320): it met every stretch bar where xatlas missed L∞ on three corpus meshes, and needs no vendored C++ or libm redirect. Nothing here was built; the spike branch `m15/15.0b-spike-xatlas` stays a throwaway.
