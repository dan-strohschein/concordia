# ADR-0461: The wire format and the replication model
- Status: Accepted (M22 gate, 2026-12-31; proposed M22 22.1b)
- Date: 2026-12-12
- Builds on: ADR-0460 (networking architecture), ADR-0062 (reflect wire encoding), ADR-0072 (replay build identity)

## Context
ADR-0460 puts a dedicated server in charge and has it replicate reflected properties to each client. That needs two things:
- a wire format: how a value, a set of changes and a version check become bits
- a replication model: what each connection is sent, and when

The engine already has a canonical byte encoding for every reflected value (`concordia_reflect::wire`, ADR-0062): one value has exactly one byte sequence. The network should not grow a second value serializer next to it.

## Decision (proposed)
### The wire format (`concordia-net-wire`)
1. **Values are reflect wire bytes.** A replicated property's value is its `concordia_reflect::wire` canonical encoding. The network adds only bit packing (`BitWriter`/`BitReader`, least significant bit first, varints in 7-bit groups) and optional quantization.
2. **Quantization is per property** (`Quantize`):
   - `Exact`: a varint length, then the bytes (at most 1 MiB).
   - `Range { min, max, bits }`: each float is clamped to `[min, max]` and stored as a `bits`-bit fixed-point number (1 to 32 bits). The error is at most half a step, `(max - min) / (2^bits - 1) / 2`, plus `f32` rounding.
   - `Unit { bits }`: the same rule over `[-1, 1]`.
   - `Rotation { bits }`: "smallest three". The quaternion is normalised and negated if needed so its largest component is positive (q and −q are the same rotation). The largest component's index takes 2 bits, and the other three take `bits` bits each over `[-1/√2, 1/√2]`. The receiver rebuilds the largest component from the unit length.
   - NaN is an error; infinities and other out-of-range values clamp. A rule is valid only with bits in range (rotations 2 to 32) and a finite `min < max`.
3. **How the codec knows the shape.** The hot path carries no type information. The rule and the byte length decide:
   - `Range` and `Unit` read the bytes as 1 to 4 little-endian `f32`s (`f32`, `Vec2`, `Vec3`, `Vec4`, `[f32; N]`), and send the count in 2 bits.
   - `Rotation` needs exactly one 16-byte quaternion `[x, y, z, w]`.

   Whether a rule fits a property's reflected type is checked once, when the property is registered: `ValueShape::of(&TypeInfo)` looks through newtypes and finds `Floats(n)`, `Quat` or `Opaque`, and `check_rule(shape, rule)` refuses a mismatch. `decode_checked` also validates received bytes against the type with `concordia_reflect::wire::validate`.
4. **The sender's baseline holds what the receiver holds.** `codec::round_trip` gives the bytes a receiver ends up with. Deltas compare the quantized form, so a value that moves less than a step is not resent, and the server's baseline matches the client's bit for bit.
5. **Deltas against a baseline.** A `Baseline` is a property set named by the tick it was taken on (or the empty baseline, for a full state). A delta has:
   - a header: whether there is a baseline, the baseline's tick, and the target tick, which must be later
   - the changed indices, either as a bit mask or as an ascending list of index gaps, whichever is smaller (1 bit says which)
   - each changed value, in index order

   Applying a delta to any baseline other than the one it names is refused with `BaselineMismatch`. A property absent from the current set keeps its baseline value: properties are removed by despawning, never by a delta.
6. **The handshake.** `BuildIdentity` holds the engine version, the protocol version and a content hash. The content hash is BLAKE3 over the (name, hash) fingerprint pairs, sorted by name and length-prefixed, so their order doesn't matter and a duplicate name is refused. The pairs are the replay build identity's module fingerprints (ADR-0072), passed as plain strings so the wire crate doesn't depend on replay. A Hello is the magic `CNH1`, the engine version, the protocol version and the 32-byte hash. `handshake::check` refuses a mismatch with `BuildMismatch`, naming each part that differs: engine, protocol or content.
7. **Decoding never panics.** Every length, count and index is bounded (values at most 1 MiB, at most 65,536 property slots, varints at most ten groups), and truncated input returns `Truncated`.

### The replication model (`concordia-replication`)
1. **Network ids.** The server gives each replicated entity a `NetId`. It is the same on every client and never reused within a session. Spawns carry the entity's archetype, so the client can create it, and despawns remove it.
2. **Properties and conditions.** Each replicated property has a stable `PropertyId` (component and field), its value as reflect wire bytes, the tick it last changed (from Terra's change ticks) and a `Quantize` rule. A `PropertyCondition` says who receives it:
   - `All`: every connection the entity is relevant to
   - `OwnerOnly`: only the owning connection
   - `SkipOwner`: everyone but the owner, who predicts it
   - `InitialOnly`: sent once, when the entity becomes relevant
3. **Deltas per connection against acknowledged baselines.** The server keeps, for each connection and entity, the last baseline the client acknowledged. It sends a delta against that baseline, so a lost packet is repaired by the next delta without retransmission. Only properties whose received value changed are sent.
4. **Relevance.** A `Relevance` trait decides whether an entity is relevant to a connection, given the connection's viewpoint. The engine provides always, owner only and distance, and games can add their own. An entity leaving relevance is despawned on that client, and on re-entering it gets a full state.
5. **Priority with starvation.** Each relevant entity has a priority. Every tick an entity waits, its accumulated priority grows, and it resets when the entity is sent. So nothing starves, even when the budget is tight.
6. **Byte budgets per tick.** Each connection has a `Budget` of bytes per tick, at least 64. Entities are packed in priority order until the budget is reached, and it is never exceeded. 4 players and 100+ use the same mechanism.
7. **Sources.** Replication reads the world through `ReplicationSource` (the current tick and every replicated entity). Wave 2 implements it over Terra, and test fixtures implement it in tests.

## Consequences
- One value encoding in the engine: scripts, replays and the network all use reflect wire bytes, and a reflected type is replicable without new code.
- Quantization is chosen per property by the game developer. Bandwidth falls without the codec needing types on the hot path.
- Baselines stay exact on both sides, because the server compares and stores quantized values.
- A mismatched build is refused at connect time with a reason a person can act on.
- The bit layout is a protocol: changing it bumps the protocol version in `BuildIdentity`.
