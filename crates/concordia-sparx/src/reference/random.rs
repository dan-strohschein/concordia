//! `sparx_random`: the particle RNG, a PCG hash of the instance seed, particle id, module index,
//! tick and stream (ADR-0242 item 6; Jarzynski and Olano, JCGT 2020).
//!
//! The hash chains `pcg_hash` over the words (seed low, seed high, id, module, tick, stream),
//! xoring each into the previous hash, and keeps the top 24 bits as a float in `[0, 1)`. 11.4's
//! Slang `sparx_random(ctx, stream)` computes the same bits.

/// The PCG hash of one word (Jarzynski and Olano 2020, `pcg_hash`).
pub const fn pcg_hash(v: u32) -> u32 {
    let state = v.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let word = ((state >> ((state >> 28) + 4)) ^ state).wrapping_mul(277_803_737);
    (word >> 22) ^ word
}

/// Everything a particle's random numbers depend on, except the module's own stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RandomKey {
    /// The effect instance's seed (ADR-0242 item 6).
    pub instance_seed: u64,
    /// The particle's `Id` (its instance's spawn counter).
    pub id: u32,
    /// The module's index in its emitter's stacks.
    pub module: u32,
    /// The simulation tick.
    pub tick: u32,
}

/// A uniform `f32` in `[0, 1)` for `key` and the module's `stream`.
pub fn sparx_random(key: &RandomKey, stream: u32) -> f32 {
    let words = [
        (key.instance_seed >> 32) as u32,
        key.id,
        key.module,
        key.tick,
        stream,
    ];
    let first = pcg_hash(key.instance_seed as u32);
    let hash = words.iter().fold(first, |h, w| pcg_hash(h ^ w));
    (hash >> 8) as f32 / 16_777_216.0
}

/// A `Random` module argument's draw (`sparx_argument_random`): stream
/// [`ARGUMENT_STREAM`](crate::codegen::ARGUMENT_STREAM)` + stream` at tick 0, so a particle keeps
/// it for life.
pub fn sparx_argument_random(key: &RandomKey, stream: u32) -> f32 {
    let key = RandomKey { tick: 0, ..*key };
    sparx_random(&key, crate::codegen::ARGUMENT_STREAM.wrapping_add(stream))
}

/// A `Random` `U32` argument's draw (`sparx_argument_between`): uniform in `[min(lo, hi),
/// max(lo, hi)]`, both ends included, with the Slang's `float` arithmetic.
pub fn sparx_argument_between(key: &RandomKey, stream: u32, lo: u32, hi: u32) -> u32 {
    let (a, b) = (lo.min(hi), lo.max(hi));
    let span = b.wrapping_sub(a).wrapping_add(1) as f32;
    b.min(a.wrapping_add((sparx_argument_random(key, stream) * span) as u32))
}

/// A `Random` `I32` argument's draw (`sparx_argument_between` on `int`s).
pub fn sparx_argument_between_i32(key: &RandomKey, stream: u32, lo: i32, hi: i32) -> i32 {
    let (a, b) = (lo.min(hi), lo.max(hi));
    let span = b.wrapping_sub(a).wrapping_add(1) as f32;
    b.min(a.wrapping_add((sparx_argument_random(key, stream) * span) as i32))
}
