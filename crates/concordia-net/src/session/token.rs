//! Server-issued session tokens: player slot, generation and expiry under a BLAKE3 keyed MAC.

use rand_chacha::ChaCha20Rng;
use rand_core::{Rng, SeedableRng};

use super::{PlayerId, Tick};
use crate::NetError;

/// The encoded length of a [`SessionToken`]: slot (2) + generation (4) + expiry (8) + MAC (32).
pub const TOKEN_LEN: usize = 2 + 4 + 8 + MAC_LEN;
const MAC_LEN: usize = 32;
const SECRET_LEN: usize = 32;
const MAC_DOMAIN: &[u8] = b"concordia-net session token v1";

/// A server's 32-byte token key; never leaves the server.
#[derive(Clone)]
pub struct ServerSecret([u8; SECRET_LEN]);

impl std::fmt::Debug for ServerSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ServerSecret(..)")
    }
}

impl ServerSecret {
    /// A fresh secret from a ChaCha20 generator seeded with OS entropy.
    pub fn from_os_entropy() -> Result<Self, NetError> {
        let mut seed = [0u8; SECRET_LEN];
        os_random()
            .fill(&mut seed)
            .map_err(|_| NetError::Transport("the OS entropy source failed".into()))?;
        Ok(Self::from_rng(ChaCha20Rng::from_seed(seed)))
    }

    /// A deterministic secret for tests and replays; never use it for a public server.
    #[must_use]
    pub fn from_seed(seed: u64) -> Self {
        Self::from_rng(ChaCha20Rng::seed_from_u64(seed))
    }

    fn from_rng(mut rng: ChaCha20Rng) -> Self {
        let mut key = [0u8; SECRET_LEN];
        rng.fill_bytes(&mut key);
        Self(key)
    }

    /// Issues a token for `player`'s `generation`, valid until `expiry`.
    pub(crate) fn issue(&self, player: PlayerId, generation: u32, expiry: Tick) -> SessionToken {
        let mac = self.mac(player, generation, expiry);
        SessionToken {
            player,
            generation,
            expiry,
            mac,
        }
    }

    /// Whether `token`'s MAC is genuine, compared in constant time.
    pub(crate) fn verify(&self, token: &SessionToken) -> bool {
        let expected = self.mac(token.player, token.generation, token.expiry);
        constant_time_eq(&expected, &token.mac)
    }

    fn mac(&self, player: PlayerId, generation: u32, expiry: Tick) -> [u8; MAC_LEN] {
        let mut hasher = blake3::Hasher::new_keyed(&self.0);
        hasher.update(MAC_DOMAIN);
        hasher.update(&player.0.to_le_bytes());
        hasher.update(&generation.to_le_bytes());
        hasher.update(&expiry.0.to_le_bytes());
        *hasher.finalize().as_bytes()
    }
}

/// The OS entropy source behind rustls's ring provider (the same one the QUIC transport uses).
// The provider is deprecated only for its key exchange groups; its random source is sound.
#[allow(deprecated)]
fn os_random() -> &'static dyn rustls::crypto::SecureRandom {
    rustls::crypto::ring::default_provider().secure_random
}

/// Compares two MACs without an early exit.
fn constant_time_eq(a: &[u8; MAC_LEN], b: &[u8; MAC_LEN]) -> bool {
    let diff = a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y));
    std::hint::black_box(diff) == 0
}

/// A session token: proof that the server gave this player slot to its holder.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct SessionToken {
    player: PlayerId,
    generation: u32,
    expiry: Tick,
    mac: [u8; MAC_LEN],
}

impl std::fmt::Debug for SessionToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionToken")
            .field("player", &self.player)
            .field("generation", &self.generation)
            .field("expiry", &self.expiry)
            .finish_non_exhaustive()
    }
}

impl SessionToken {
    /// The player slot the token claims.
    #[must_use]
    pub fn player(&self) -> PlayerId {
        self.player
    }

    /// The server tick after which the token is refused.
    #[must_use]
    pub fn expiry(&self) -> Tick {
        self.expiry
    }

    /// The slot's token generation; a newer token for the slot invalidates older ones.
    #[must_use]
    pub fn generation(&self) -> u32 {
        self.generation
    }

    /// The token's bytes, for saving or sending.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; TOKEN_LEN] {
        let mut out = [0u8; TOKEN_LEN];
        out[0..2].copy_from_slice(&self.player.0.to_le_bytes());
        out[2..6].copy_from_slice(&self.generation.to_le_bytes());
        out[6..14].copy_from_slice(&self.expiry.0.to_le_bytes());
        out[14..].copy_from_slice(&self.mac);
        out
    }

    /// Parses a token; errors unless `bytes` is exactly [`TOKEN_LEN`] long.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, NetError> {
        let bytes: &[u8; TOKEN_LEN] = bytes.try_into().map_err(|_| {
            NetError::Invalid(format!(
                "a session token is {TOKEN_LEN} bytes, got {}",
                bytes.len()
            ))
        })?;
        let (slot, rest) = bytes.split_at(2);
        let (generation, rest) = rest.split_at(4);
        let (expiry, mac) = rest.split_at(8);
        Ok(Self {
            player: PlayerId(u16::from_le_bytes(array(slot))),
            generation: u32::from_le_bytes(array(generation)),
            expiry: Tick(u64::from_le_bytes(array(expiry))),
            mac: array(mac),
        })
    }
}

/// Copies a slice whose length the caller already fixed into an array.
fn array<const N: usize>(slice: &[u8]) -> [u8; N] {
    let mut out = [0u8; N];
    debug_assert_eq!(slice.len(), N);
    out.copy_from_slice(&slice[..N]);
    out
}
