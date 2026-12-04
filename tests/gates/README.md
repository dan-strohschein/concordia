Milestone gate tests: `m<n>_<name>.rs` (`M-1` uses prefix `m_minus1`), run with `just gate M<n>`. Each file is a module of the `integration` test binary: declare it in `tests/integration/main.rs` (`#[path = "../gates/<file>.rs"] mod <file>;`); its snapshots are `snapshots/integration__<file>__<name>.snap`.

Live gates (`just gate-live M<n>`, a real Claude Code session on a subscription) commit a small RON report per passing run under `live-reports/M<n>/` (no transcripts).

Private port gates (`just gate-port M<n>`, M5 5.9) are `port_m<n>.rs`: one ignored test that runs `concordia_tests::port_gate` on the reference port through `CONCORDIA_PORT_SRC`/`CONCORDIA_PORT_PROJECT`, with the expectations in the port project's `port/gate.ron`. They fail, never skip, without the port, and `just gate-tests` never selects them. See `docs/guides/porting-from-godot.md`, "The private port gate".
