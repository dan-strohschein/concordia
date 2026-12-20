# ADR-0510: CI runs the guest mirror drift checks
- Status: Accepted (2026-12-20; author's decision; M21 21.83)
- Date: 2026-12-20
- Amends: ADR-0071 (fast CI, manual regression suite)

## Context
Guests hold copies of engine types (Lamplight's `lamplight-types`, `concordia-script-guest`'s components, ADR-0062). The wire layout is positional, so an engine field a mirror lacks breaks every read of that component inside the module. Two drift tests caught this, but they lived in `concordia-tests` and built an `Engine` from the Lamplight example to get the type registry: the whole workspace, so only the manual regression ran them, and drift (M21 21.78's `RigidBody.locks`) reached main.

## Decision
1. **A light test crate.** `tests/mirrors` (`concordia-mirror-tests`, `publish = false`) holds the drift check. It builds a `TypeRegistry` from an explicit list of the engine types the guests mirror (registration adds every named type they refer to) instead of running an engine, and depends only on the crates that define them, `concordia-script-guest`, `lamplight-types` and `serde_json`. Same coverage and messages as before; the old copy is gone.
2. **CI runs it.** `just mirrors` (`cargo test -p concordia-mirror-tests`) in a `mirrors` job of `ci.yml` on ubuntu-24.04, with the same `rust-cache` settings (saved only from main). No GPU, Slang or WASM fixtures.
3. **The hygiene test** requires `just mirrors` in `ci.yml` and still forbids `nextest run`, gates and macOS jobs there.

## Consequences
- A mirror out of step with an engine type fails the PR, in a few minutes.
- A newly mirrored engine type must be added to the crate's engine list as well as its mirror list; a mirror whose engine type is missing reports "not an engine type".
- Still no other tests run automatically (ADR-0071 stands).
