//! 22.2c: the `[net]` engine module.

use concordia_api::EngineModule;

use crate::NetSection;

/// The `[net]` module.
#[derive(Debug, Clone)]
pub struct NetModule {
    section: NetSection,
}

impl NetModule {
    /// The module for `section` (checked).
    pub fn new(section: NetSection) -> Result<Self, crate::NetEngineError> {
        section.check()?;
        Ok(Self { section })
    }

    /// Its configuration.
    pub fn section(&self) -> &NetSection {
        &self.section
    }
}

impl EngineModule for NetModule {
    fn name(&self) -> &'static str {
        "net"
    }
}
