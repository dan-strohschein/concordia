# The 100-player scale test
Status: written 2026-12-30 (M22 22.4c, decision N8). **Not built.** M22 proves four players; this says how to prove a hundred, once the rest of the engine is complete.

## The question
Can one `concordia-server` host 100 players in one world, holding its tick rate, without any player's game getting worse than with four?

## What runs
**The server** is the real binary, packaged with `concordia package --server`, on its own machine. Nothing is stubbed: scripts, physics, AI and replication all run.

**The bots** are real clients without a window. Each is a headless engine that joins over QUIC, predicts, interpolates and checks world hashes, exactly as `server_runs_headless_on_linux_ci` does for one client. A bot differs from a player only in where its input comes from.

**The world** is a scaled co-op yard: 400 m across, 100 fighters, 300 husks, up to 200 bolts and 200 embers. Replicated entities: about 800.

**Bot input** is scripted from a seed (the co-op test's `play`: walk to the nearest ember, keep off husks, fire, grab), so a run repeats. Three scripts:

| Script | What the bots do | What it stresses |
|---|---|---|
| Spread | Each keeps to its own part of the yard | The base cost per player |
| Groups | 10 groups of 10 roam | The expected case; the pass lines apply here |
| Crowd | All 100 walk to the middle and fight | The worst case: everything is relevant to everyone |

**The connection** of each bot is simulated with `[net.simulate]`: a quarter each at 20, 50, 100 and 150 ms round trip, with 10 ms jitter and 1% loss.

## Hardware
| Machine | What | Why |
|---|---|---|
| Server | 8 dedicated cores at 3 GHz or more, 16 GB, 1 Gbit/s, Linux x86_64 | A common rented game server |
| Bots | 2 to 4 machines like it, on the same network | Bots must never be the limit |

Before each run, measure how many bots one machine carries with its CPU under 70%, and use at least that many machines. A run where any bot falls below its tick rate is void, not failed.

## Settings
| Setting | Value | Note |
|---|---|---|
| `[sim] rate_hz` | 60, then 30 | 30 is the fallback if 60 doesn't fit |
| `max_players` | 100 | The setting allows 255 |
| `budget_bytes_per_tick` | 1200 | A snapshot is one datagram a tick, so at most 1149 bytes whatever this says |
| `relevance_radius` | 60 m | Also 30 and 90, to draw the curve |
| `dormant_after_ticks` | 60 | |
| `rewind_cap_ms` | 350 | |
| `checkpoint_every` | 60 | Also 0, to see what the checks cost |

## Budgets
A tick at 60 Hz lasts 16.7 ms. The server may use 12 ms of it; the rest is for uneven frames.

| Part of the tick | For 100 players | Per player |
|---|---|---|
| Receiving: polls, inputs, acknowledgements, RPCs | 2 ms | 20 µs |
| Simulation: scripts, physics, AI | 5 ms | 50 µs |
| Replication: relevance, diffs, packing | 4 ms | 40 µs |
| Sending and world-hash checks | 1 ms | 10 µs |

| Traffic | Per player | For 100 players |
|---|---|---|
| Down, the hard limit (1149 bytes × 60) | 69 kB/s | 55 Mbit/s |
| Down, the average in Groups | 30 kB/s | 24 Mbit/s |
| Up (inputs, acknowledgements) | 10 kB/s | 8 Mbit/s |

These are payload bytes; QUIC, UDP and IP headers add to them. The CPU numbers are starting targets, not measurements: the first run at 4, 10 and 25 bots replaces them with what a player really costs.

## What is measured
- **Server, every tick:** the time of each part above, the whole tick, late ticks, memory.
- **Server, every second and player:** bytes sent and received by kind, entities relevant and dormant, how long the longest-waiting entity waited for room in the budget.
- **Bot:** round trip, corrections per minute and their size, how often interpolation ran out of snapshots, world-hash mismatches, ticks skipped.
- **Whole run:** joins, drops, refusals, forged or clamped messages.

Reports are files, as `concordia-perf` writes them, so two runs can be compared.

## The runs
1. **Ramp:** 4, 10, 25, 50, 75, 100 bots in Groups, 2 minutes each. It shows whether cost per player stays flat.
2. **Soak:** 100 bots in Groups for 60 minutes.
3. **Crowd:** 100 bots in Crowd for 10 minutes.
4. **Storm:** during a soak, 25 bots leave at once and rejoin within 10 seconds; then 25 connections are cut and reconnect.
5. **Hostile:** 5 of the 100 bots send forged RPCs and malformed packets as fast as they can.

## Pass lines
| Run | Passes when |
|---|---|
| Soak | 99% of ticks take under 12 ms and 99.9% under 16.7 ms; memory grows by less than 5% after the first 10 minutes; no bot is dropped |
| Soak | No world-hash mismatch; corrections per bot no more than 1.5 times those with 4 bots |
| Soak | Down stays within the average above; a relevant entity never waits more than 0.5 s for an update |
| Ramp | Replication cost per player at 100 is at most twice that at 25 |
| Crowd | No crash and no bot dropped; 99% of ticks under 16.7 ms; nearer entities update more often than farther ones |
| Storm | Every bot is back within 5 s of asking; no other bot sees more than 2 late ticks in a row |
| Hostile | Every forged call is refused; the other 95 bots pass the soak's lines |

If 60 Hz fails and 30 Hz passes, the result is "100 players at 30 Hz", recorded as such.

## What the engine needs first
1. **A bot runner:** `concordia bots --connect <addr> --count <n> --script <name> --seed <n>`, many clients in one process, sharing one loaded package. A process per bot, as the play-test uses, costs too much memory for 25 to a machine.
2. **Timings of the server's tick by part,** in the log and in `net.stats`. Today it reports bytes, not time.
3. **A way to read a server's numbers from outside.** The server has no Engine API; a metrics file written once a second is enough.
4. **Replication on several threads.** `NetServer::build_packets` handles connections one after another. Each connection's packing is independent, so it can use the job system. Measure first.
5. **More than one datagram a tick, or lower update rates for far entities.** Every relevant entity competes for one datagram by priority; the Crowd run shows whether that is enough.
6. **The scaled yard,** generated from a seed.

Build 1 to 3 and the scaled yard first, run the ramp up to 25 bots, and let its numbers decide whether 4 and 5 are needed.
