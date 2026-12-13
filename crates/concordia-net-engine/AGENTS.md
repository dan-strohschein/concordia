# concordia-net-engine: agent guide

## Purpose
The `[net]` engine module (M22 wave 2, ADR-0460, ADR-0461). It turns the wave 1 crates
(`concordia-net`, `concordia-net-wire`, `concordia-replication`) into a running session inside the
engine: roles, the Terra replication bridge, RPC dispatch, relevance, the `net.*` tools, network
replays and world-hash checks.

## Modules (wave 2 step that owns each)
- `config`: `[net]` (`NetSection`, `NetRole`) and the channel layout. Shared.
- `types`: `NetOwner`, `NetEntity`, `NetMap`. Shared.
- `bridge` (22.2a): property table, `TerraSource`, client apply, presentation check.
- `rpc` (22.2b): RPC registry, encode/decode, dispatch under `player:<n>`.
- `roles`, `driver`, `module` (22.2c): role tags, ownership, the server and client drivers.
- `relevance`, `methods`, `stats` (22.2d): grid relevance, dormancy, `net.*` tools, bandwidth.
- `record`, `checks` (22.2e): network replays and hash checkpoints.

## Invariants
- Standalone (no `[net]`, or `role = "standalone"`) adds nothing: same schedule, same hashes.
- Every server-side change an RPC causes is attributed to `player:<n>`.
- Presentation-only components never replicate.

## How to test
`cargo nextest run -p concordia-net-engine`. Tests run a server and clients in one process over
`concordia_net::memory`.

## References (clean room)
See ADR-0460 and ADR-0461 and the wave 1 crates' `AGENTS.md`.
