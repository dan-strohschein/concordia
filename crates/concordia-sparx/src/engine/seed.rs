//! Instance seeds (ADR-0242 item 6): the first 8 bytes of BLAKE3 over (session seed, entity,
//! emitter), so particle randomness depends on no thread count, dispatch order or frame rate.

use concordia_core::id::EntityId;

/// The hash domain of derived instance seeds.
const DOMAIN: &[u8] = b"concordia.sparx.instance_seed.v1";
/// The hash domain of seeds derived from an `VfxEffect`'s fixed `seed`.
const FIXED_DOMAIN: &[u8] = b"concordia.sparx.fixed_seed.v1";

/// Emitter `emitter`'s seed in the effect on `entity`: BLAKE3 over the domain, `session_seed`
/// (LE), the entity's UUID bytes and the emitter name (LE length, then UTF-8), first 8 bytes
/// as LE. With a fixed `seed`, the session and entity are replaced by it (same look anywhere),
/// and the emitter name still keeps emitters apart.
pub fn instance_seed(session_seed: u64, entity: EntityId, emitter: &str, seed: Option<u64>) -> u64 {
    let Some(fixed) = seed else {
        let mut h = blake3::Hasher::new();
        h.update(DOMAIN);
        h.update(&session_seed.to_le_bytes());
        h.update(entity.as_uuid().as_bytes());
        return finish(h, emitter);
    };
    fixed_seed(fixed, emitter)
}

/// Emitter `emitter`'s seed in an effect with the fixed `seed` (`VfxEffect::seed`): the same on
/// any entity in any session.
pub fn fixed_seed(seed: u64, emitter: &str) -> u64 {
    let mut h = blake3::Hasher::new();
    h.update(FIXED_DOMAIN);
    h.update(&seed.to_le_bytes());
    finish(h, emitter)
}

/// Hashes the emitter name (LE length, then UTF-8) and keeps the first 8 bytes as LE.
fn finish(mut h: blake3::Hasher, emitter: &str) -> u64 {
    h.update(&(emitter.len() as u64).to_le_bytes());
    h.update(emitter.as_bytes());
    let mut first = [0u8; 8];
    first.copy_from_slice(&h.finalize().as_bytes()[..8]);
    u64::from_le_bytes(first)
}
