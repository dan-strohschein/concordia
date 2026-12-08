//! The test stand-in for a human's confirmation of `concordia plugin approve|grant|revoke`
//! (review fix S2, ADR-0141). The CLI asks a human at a terminal; the gate and the CLI tests,
//! which have none, set [`CONFIRM_ENV`] to the secret [`create_test_secret`] wrote into the
//! project's path-gated [`CONFIRM_SECRET`]. A real project never holds that file.

use std::hash::{BuildHasher, RandomState};
use std::path::Path;

/// The environment variable that carries the test confirmation.
pub const CONFIRM_ENV: &str = "CONCORDIA_HUMAN_CONFIRM";
/// The project-relative file holding the per-run secret (path-gated: no agent may write it).
pub const CONFIRM_SECRET: &str = ".concordia/human-confirm.secret";
/// Hex characters in a valid secret (256 bits).
const SECRET_LEN: usize = 64;

/// Why a test confirmation was refused.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ConfirmError {
    /// The project holds no valid secret, so the stand-in is off.
    #[error("this project has no test confirmation")]
    NoSecret,
    /// The value given is not the project's secret.
    #[error("the test confirmation does not match")]
    Mismatch,
}

/// Accepts `given` only if it equals the valid secret in `root`'s [`CONFIRM_SECRET`].
pub fn check_test_confirmation(root: &Path, given: &str) -> Result<(), ConfirmError> {
    let stored =
        std::fs::read_to_string(root.join(CONFIRM_SECRET)).map_err(|_| ConfirmError::NoSecret)?;
    let stored = stored.trim_end_matches('\n');
    if !is_secret(stored) {
        return Err(ConfirmError::NoSecret);
    }
    // Compared as BLAKE3 hashes, whose equality is constant-time.
    match blake3::hash(stored.as_bytes()) == blake3::hash(given.as_bytes()) {
        true => Ok(()),
        false => Err(ConfirmError::Mismatch),
    }
}

/// Writes a fresh random secret to `root`'s [`CONFIRM_SECRET`] and returns it. Tests and the
/// gate only: [`confirm_for_tests`] is the helper they call.
pub fn create_test_secret(root: &Path) -> std::io::Result<String> {
    let secret = random_secret();
    let path = root.join(CONFIRM_SECRET);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, &secret)?;
    Ok(secret)
}

/// Lets `command` (a `concordia plugin …` run in project `root`) confirm as the test's human:
/// creates the project's secret once, then sets [`CONFIRM_ENV`] to it.
pub fn confirm_for_tests(command: &mut std::process::Command, root: &Path) -> std::io::Result<()> {
    let secret = match std::fs::read_to_string(root.join(CONFIRM_SECRET)) {
        Ok(stored) if is_secret(stored.trim_end_matches('\n')) => stored,
        _ => create_test_secret(root)?,
    };
    command.env(CONFIRM_ENV, secret.trim_end_matches('\n'));
    Ok(())
}

fn is_secret(text: &str) -> bool {
    text.len() == SECRET_LEN
        && text
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// 256 random bits as lowercase hex, from the OS-seeded keys of `RandomState`.
fn random_secret() -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"concordia human-confirm secret v1");
    for i in 0..4u64 {
        hasher.update(&RandomState::new().hash_one(i).to_le_bytes());
    }
    hasher.update(&std::process::id().to_le_bytes());
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    hasher.update(&nanos.to_le_bytes());
    hasher.finalize().to_hex().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_created_secret_confirms_and_nothing_else_does() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            check_test_confirmation(dir.path(), "x"),
            Err(ConfirmError::NoSecret)
        );
        let secret = create_test_secret(dir.path()).unwrap();
        assert!(is_secret(&secret), "{secret}");
        assert_eq!(check_test_confirmation(dir.path(), &secret), Ok(()));
        assert_eq!(
            check_test_confirmation(dir.path(), &"0".repeat(64)),
            Err(ConfirmError::Mismatch)
        );
        assert_ne!(
            create_test_secret(dir.path()).unwrap(),
            secret,
            "fresh per run"
        );
    }
}
