# concordia-net-wire: agent guide

## Purpose
The network wire format (M22 22.1b, ADR-0461). Values travel as `concordia-reflect` canonical wire bytes (ADR-0062). This crate adds bit packing, per-property quantization, deltas against an acknowledged baseline and the build-identity handshake. It holds no sockets and no replication policy.

## Public entry points
- `BitWriter` / `BitReader`: bits least significant first, varints in 7-bit groups
- `Quantize` (`Exact`, `Range`, `Unit`, `Rotation`): `validate`, `is_exact`, `max_error`, `encode_f32`/`decode_f32`, `encode_rotation`/`decode_rotation` ("smallest three")
- `codec`:
  - `encode_value`/`decode_value` (bytes plus a rule)
  - `decode_checked` (also runs `concordia_reflect::wire::validate`)
  - `round_trip` (what the receiver gets)
  - `ValueShape::of(&TypeInfo)` and `check_rule`, run once when a property is registered
  - `MAX_VALUE_BYTES`
- `delta`:
  - `PropertyIndex`, `PropertyValues`, `Baseline` (`empty`, `at`, `tick`, `values`), `DeltaHeader`, `Written`
  - `write_delta`, `read_delta_header`, `apply_delta`, `read_delta`
- `handshake`: `BuildIdentity::new(engine, protocol, &[(name, hash)])`, `BuildIdentity::validate`, `encode_hello`/`decode_hello`, `check(&ours, &theirs)`, `HELLO_MAGIC`
- `WireError` (`Truncated`, `Invalid`, `BuildMismatch`, `Reflect`, `BaselineMismatch`)

## Invariants
- **One value serializer.** Values are reflect wire bytes; never add a second value encoding here.
- **Decoding never panics** on any input. Lengths, counts and indices are bounded (values at most 1 MiB, at most 65,536 property slots, varints at most ten groups), and truncation returns `Truncated`.
- **Quantization:**
  - NaN is an error; other out-of-range values clamp.
  - A float's error is at most half a step plus `f32` rounding.
  - Rotations are normalised and sign-flipped so the dropped (largest) component is positive.
- **The codec carries no type on the hot path.** The rule and the byte length decide: `Range`/`Unit` take 1 to 4 `f32`s with a 2-bit count, and `Rotation` takes one 16-byte quaternion. `check_rule` enforces fit at registration.
- **Deltas compare quantized values** (`round_trip`), so `Written::next` equals what the receiver reconstructs. A delta applies only to the baseline it names, and its target tick is later than its baseline's.
- **`BuildIdentity` content is order-independent:** BLAKE3 over the sorted, length-prefixed (name, hash) pairs. Duplicate names are refused. The crate does not depend on `concordia-replay`.
- Changing any bit layout is a protocol change: bump the protocol version.

## Common tasks
- **Send a new property:** pick a `Quantize` rule, run `check_rule` against its `ValueShape::of(&TypeInfo)` once at registration, then `encode_value`/`decode_checked`.
- **Change the delta format:** edit `delta` and keep `write_delta`/`read_delta` symmetric; bump the protocol in `BuildIdentity` so old builds are refused at `handshake::check`.

## How to test
`cargo nextest run -p concordia-net-wire`. Planned tests: `values_round_trip`, `quantized_values_stay_within_their_error`, `a_delta_against_its_baseline_reconstructs_the_value`, `a_mismatched_build_is_refused_with_a_reason`.

## Don'ts
- Don't add sockets or replication policy here; this crate is bytes only.
- Don't decode untrusted bytes without `decode_checked`; decoding never panics.

## Status
M22 22.1b built (ADR-0461 Proposed).

## References
- Glenn Fiedler, *Gaffer On Games*: public articles "Snapshot Compression" (smallest-three quaternions, bounded quantization) and "State Synchronization" / "Reading and Writing Packets" (bit packing, deltas against acknowledged baselines). Read for technique only; the code is our own.
- BLAKE3 specification and `blake3` crate documentation.
- ADR-0062 (reflect wire encoding), ADR-0072 (build identity), ADR-0460, ADR-0461.
