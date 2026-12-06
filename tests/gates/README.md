Milestone gate tests: `m<n>_<name>.rs` (`M-1` uses prefix `m_minus1`), run with `just gate M<n>`. Each file is a module of the `integration` test binary: declare it in `tests/integration/main.rs` (`#[path = "../gates/<file>.rs"] mod <file>;`); its snapshots are `snapshots/integration__<file>__<name>.snap`.

Live gates (`just gate-live M<n>`, a real Claude Code session on a subscription) commit a small RON report per passing run under `live-reports/M<n>/` (no transcripts).

Private port gates (`just gate-port M<n>`, M5 5.9) are `port_m<n>.rs`: one ignored test that runs `concordia_tests::port_gate` on the reference port through `CONCORDIA_PORT_SRC`/`CONCORDIA_PORT_PROJECT`, with the expectations in the port project's `port/gate.ron`. They fail, never skip, without the port, and `just gate-tests` never selects them. See `docs/guides/porting-from-godot.md`, "The private port gate".

Some gate items are crate tests, which `just gate-tests M<n>` selects by name in its `extra` arm (M5, M9, M11, M13, M15, M16); the recipe's comment says which. M15 (`m15_uvs.rs`, automatic UVs) runs the unwrapper end to end and selects its determinism, bars and chart-count tests and 15.2b's byte-identity pins; it never pins unwrap output itself, so an `ALGORITHM_VERSION` bump re-pins only the crate's tests.
