//! Which `concordia:evolve` world versions a host loads: the current minor and the previous one
//! (N-1, ADR-0144).

use semver::Version;

/// The `concordia:evolve` world version this crate's bindings speak (`wit/concordia-evolve`).
pub const EVOLVE_WORLD: Version = Version::new(0, 1, 0);

/// The package prefix of every `concordia:evolve` import.
const PACKAGE: &str = "concordia:evolve/";

/// How a component's world version relates to the host's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorldMatch {
    /// The host's own minor version.
    Current,
    /// The previous minor version (N-1), still loaded.
    Previous,
}

/// A world version the host refuses, naming the component's and the host's.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WorldError {
    /// The component imports no `concordia:evolve` interface.
    #[error(
        "the component is not a concordia:evolve plugin: it imports no concordia:evolve interface \
         (build it with concordia-evolve-api's export_plugin! and the `wasm` feature)"
    )]
    NotAPlugin,
    /// A `concordia:evolve` import has no parsable version.
    #[error("the component's import {import:?} has no concordia:evolve version")]
    Unversioned {
        /// The import name.
        import: String,
    },
    /// Built against a world older than N-1.
    #[error(
        "the plugin was built against concordia:evolve@{component}, older than this host's \
         concordia:evolve@{host} and its previous minor version; rebuild it against \
         concordia:evolve@{host}"
    )]
    Older {
        /// The component's world version.
        component: Version,
        /// The host's world version.
        host: Version,
    },
    /// Built against a newer world than the host's.
    #[error(
        "the plugin was built against concordia:evolve@{component}, newer than this host's \
         concordia:evolve@{host}; update the engine or rebuild the plugin against \
         concordia:evolve@{host}"
    )]
    Newer {
        /// The component's world version.
        component: Version,
        /// The host's world version.
        host: Version,
    },
}

/// The world version a host speaks, and the rule for what it accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldVersion {
    host: Version,
}

impl Default for WorldVersion {
    fn default() -> Self {
        Self::speaking(EVOLVE_WORLD)
    }
}

impl WorldVersion {
    /// A host speaking `host` (only tests pretend a later world than [`EVOLVE_WORLD`]).
    pub fn speaking(host: Version) -> Self {
        Self { host }
    }

    /// The host's world version.
    pub fn host(&self) -> &Version {
        &self.host
    }

    /// Whether a component built against `component` loads: same major, and the same or the
    /// previous minor (patch versions never matter).
    pub fn accepts(&self, component: &Version) -> Result<WorldMatch, WorldError> {
        let (c, h) = (component, &self.host);
        if (c.major, c.minor) == (h.major, h.minor) {
            return Ok(WorldMatch::Current);
        }
        if c.major == h.major && c.minor + 1 == h.minor {
            return Ok(WorldMatch::Previous);
        }
        if (c.major, c.minor) > (h.major, h.minor) {
            return Err(WorldError::Newer {
                component: c.clone(),
                host: h.clone(),
            });
        }
        Err(WorldError::Older {
            component: c.clone(),
            host: h.clone(),
        })
    }
}

/// The `concordia:evolve` version a component was built against, from its import names
/// (`concordia:evolve/host@0.1.0`; the guest SDK always imports `host`).
pub fn imported_world<'a>(
    imports: impl IntoIterator<Item = &'a str>,
) -> Result<Version, WorldError> {
    let import = imports
        .into_iter()
        .find(|name| name.starts_with(PACKAGE))
        .ok_or(WorldError::NotAPlugin)?;
    import
        .split_once('@')
        .and_then(|(_, v)| Version::parse(v).ok())
        .ok_or_else(|| WorldError::Unversioned {
            import: import.to_owned(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn the_current_and_previous_minor_load() {
        let host = WorldVersion::speaking(v("0.2.0"));
        assert_eq!(host.accepts(&v("0.2.3")), Ok(WorldMatch::Current));
        assert_eq!(host.accepts(&v("0.1.0")), Ok(WorldMatch::Previous));
        assert!(matches!(
            host.accepts(&v("0.0.9")),
            Err(WorldError::Older { .. })
        ));
        assert!(matches!(
            host.accepts(&v("0.3.0")),
            Err(WorldError::Newer { .. })
        ));
        assert!(matches!(
            host.accepts(&v("1.2.0")),
            Err(WorldError::Newer { .. })
        ));
    }

    #[test]
    fn the_version_comes_from_the_evolve_import() {
        let names = ["wasi:io/streams@0.2.6", "concordia:evolve/host@0.1.2"];
        assert_eq!(imported_world(names), Ok(v("0.1.2")));
        assert_eq!(
            imported_world(["wasi:cli/stdout@0.2.6"]),
            Err(WorldError::NotAPlugin)
        );
        assert!(matches!(
            imported_world(["concordia:evolve/host"]),
            Err(WorldError::Unversioned { .. })
        ));
    }
}
