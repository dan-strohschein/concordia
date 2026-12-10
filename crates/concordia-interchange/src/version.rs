//! `schema_version`: `major.minor`. Minor versions are additive; a major bump needs a migration.

/// The major version this engine reads.
pub const SUPPORTED_MAJOR: u32 = 1;
/// The newest minor version this engine knows (newer minors load, with unknown fields reported).
pub const CURRENT_MINOR: u32 = 16;
/// The version this engine writes.
pub const CURRENT_VERSION: &str = "1.16";

/// A parsed `major.minor` version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SchemaVersion {
    /// Breaking changes.
    pub major: u32,
    /// Additive changes.
    pub minor: u32,
}

impl SchemaVersion {
    /// Parses `major.minor` (both decimal, no sign, no extra parts).
    pub fn parse(text: &str) -> Result<Self, crate::IxError> {
        let bad = || crate::IxError::BadVersion(text.to_owned());
        let (major, minor) = text.split_once('.').ok_or_else(bad)?;
        let number = |s: &str| {
            (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
                .then(|| s.parse::<u32>().ok())
                .flatten()
                .ok_or_else(bad)
        };
        Ok(Self {
            major: number(major)?,
            minor: number(minor)?,
        })
    }

    /// Refuses a major version this engine can't read.
    pub fn check_supported(self) -> Result<Self, crate::IxError> {
        match self.major == SUPPORTED_MAJOR {
            true => Ok(self),
            false => Err(crate::IxError::UnsupportedVersion {
                found: format!("{}.{}", self.major, self.minor),
                supported: format!("{SUPPORTED_MAJOR}.x (newest known {CURRENT_VERSION})"),
            }),
        }
    }

    /// Whether it is newer than the newest minor this engine knows.
    pub fn is_newer_minor(self) -> bool {
        self.major == SUPPORTED_MAJOR && self.minor > CURRENT_MINOR
    }
}
