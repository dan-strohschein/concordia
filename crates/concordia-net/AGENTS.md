# concordia-net: agent guide

## Purpose
Networking transport for M22 (ADR-0460): a synchronous, tick-driven `Transport` trait (the fixed-step loop polls it and never awaits), QUIC over quinn and rustls with the ring provider and pinned per-server development certificates (`quic`), an in-memory transport for tests (`memory`), a seeded link simulator (`link`), and sessions on top (`session`). `ChannelTable` (crate root) configures channels for every transport. Sessions reuse `concordia_net_wire::BuildIdentity` and `handshake::check`.

## Public entry points
- `link::LinkSimulator<T: Transport>` (22.1c): wraps any transport with per-peer, per-direction `PeerLink`/`LinkSettings` (latency, jitter, loss, duplication, reordering, bandwidth cap); simulated clock (`advance`, `set_now`, `poll_at`), seeded ChaCha8, `stats()` counters. Loss, duplication and reordering touch only `Delivery::Unreliable`.
- `session::{SessionServer, SessionClient}<T: Transport>` (22.1e): join handshake (`Hello` with `BuildIdentity` and an optional `SessionToken`; `Welcome`/`Refused`), `ServerEvent`/`ClientEvent`, `SessionServer::send_snapshot` for the full snapshot after `Joined`/`Reconnected`, reconnect within `ServerConfig::grace`, graceful `leave`, `ServerSecret::{from_os_entropy, from_seed}`. Time is a caller `Tick` passed to `SessionServer::poll`.
- `quic::{QuicTransport, QuicConfig, QuicConfigBuilder, ChannelTable, CertificatePin}` (22.1a): `QuicTransport::server(&config, bind) -> (transport, pin)` with a fresh rcgen self-signed certificate; `QuicTransport::client(&config, server_addr, pin)` trusts exactly that certificate. Reliable-ordered channels are one uni stream per channel per direction (channel byte, then u32 big-endian length-prefixed frames); unreliable channels are datagrams prefixed with the channel byte. quinn runs on a tokio runtime the transport owns. `memory::{MemoryTransport::pair, MemoryHub::{new, connect}}` (22.1a): in-process endpoints with the same semantics, never dropping anything themselves.

## Invariants
- Sessions (22.1e): tokens are slot + generation + expiry under a BLAKE3 keyed MAC with a per-server 32-byte secret, compared in constant time; a reclaim or refresh rotates the generation, so older tokens are refused. A dropped player's slot is held for `grace` ticks, then freed (`Left { GraceExpired }`); a graceful leave frees it at once. The cap (1..=1024) counts held slots. The control channel must be reliable-ordered; control decoding never panics. No wall clock: the caller's tick drives every timer.

## Common tasks
- **Test over a bad link:** wrap any `Transport` in `link::LinkSimulator` with per-peer `LinkSettings`, seed it, and drive time with `advance`/`set_now`.
- **Run a session in a test:** `memory::MemoryTransport::pair()` (or `MemoryHub`) under `session::{SessionServer, SessionClient}`, polling the server with your own `Tick`.
- **Add a transport:** implement `Transport` (synchronous, never awaiting) and configure its channels from `ChannelTable`.

## How to test
`cargo nextest run -p concordia-net` (`tests/quic.rs` uses a recording UDP relay on 127.0.0.1; `tests/memory.rs`, `tests/link.rs`, `tests/session.rs` are deterministic)

## Don'ts
- Don't await or block in a `Transport`; the fixed-step loop polls it.
- Don't read the wall clock; sessions run on the caller's tick.
- Don't trust any certificate but the pinned one.

## Status
M22 22.1a (transport), 22.1c (link simulator) and 22.1e (sessions) built; ADR-0460 Proposed.

## References
- Link simulator (22.1c): the Linux netem documentation (tc-netem(8): delay with jitter, loss, duplicate, reorder, rate) and Glenn Fiedler's public "Networking for Game Programmers" articles on testing under simulated latency and loss.
- Sessions (22.1e): Glenn Fiedler's public netcode.io standard (server-issued connect tokens with expiry, private-key MAC, refusing expired or forged tokens) and the BLAKE3 specification's keyed-hash mode.
- Transport (22.1a): RFC 9000 (QUIC transport: streams, idle timeout, keep-alive, minimum 1200-byte path MTU), RFC 9001 (QUIC with TLS 1.3), RFC 9221 (unreliable datagrams), and the public docs of quinn 0.11, rustls 0.23 (custom `ServerCertVerifier`, ring provider) and rcgen 0.13.

M22 22.3e: `SessionClient::transport_mut` gives the transport under a session, so `concordia-net-engine` can move and change its link simulator.
