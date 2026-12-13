//! The version handshake: peers must run the same build (filled in by 22.1b).

/// What a peer runs: the engine version, a protocol version and a hash of the game's code and
/// content (from the replay build identity's module fingerprints, ADR-0072).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildIdentity {
    /// Engine version.
    pub engine: String,
    /// The network protocol version.
    pub protocol: u32,
    /// BLAKE3 of the game's code and content fingerprints, hex.
    pub content: String,
}
