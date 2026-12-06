//! Host bindings of `concordia:evolve/plugin@0.1.0`; `concordia:game` is the gameplay world's.
//! When 0.2.0 ships, these stay as the N-1 bindings beside a `v0_2` module (ADR-0144).

#![allow(missing_docs, clippy::all)]

wasmtime::component::bindgen!({
    world: "concordia:evolve/plugin@0.1.0",
    path: ["../../wit/concordia-game", "../../wit/concordia-evolve"],
    with: {
        "concordia:game/host": crate::bindings::concordia::game::host,
        "concordia:game/types": crate::bindings::concordia::game::types,
    },
});
