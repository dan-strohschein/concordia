//! The `rig` engine module (`[rig]`): custom units and the unit catalogue (12.7); `RigInstance`,
//! processors, importers and rig fingerprints (12.6b) and the `rig.*` methods (12.9) build on it.

use std::sync::Arc;

use concordia_api::{ApiError, ApiErrorKind, EngineModule, Fingerprint, ModuleResource};

use crate::unit::{CustomUnit, UnitRegistry, UnitRegistryError, catalogue};

/// The module's name (`[rig]`).
pub const MODULE: &str = "rig";

/// The unit catalogue's URI.
pub const UNIT_CATALOGUE_URI: &str = "concordia://rig/units";

/// The rig module: the registered custom units, which every rig of the project may use.
#[derive(Debug, Default)]
pub struct RigModule {
    units: Arc<UnitRegistry>,
}

impl RigModule {
    /// A rig module with the built-in units only.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds Rust custom units (`<module>/<name>`); a name registered twice is an error.
    pub fn with_units(
        mut self,
        units: impl IntoIterator<Item = CustomUnit>,
    ) -> Result<Self, UnitRegistryError> {
        let registry = Arc::make_mut(&mut self.units);
        for unit in units {
            registry.register(unit)?;
        }
        Ok(self)
    }

    /// The custom units: the `UnitCatalog` to validate and compile this project's rigs with.
    pub fn units(&self) -> &UnitRegistry {
        &self.units
    }

    /// The unit catalogue resource.
    fn catalogue_resource(&self) -> ModuleResource {
        let units = Arc::clone(&self.units);
        ModuleResource::new(
            UNIT_CATALOGUE_URI,
            "rig-units",
            "Every rig unit, built-in and custom: fields, types, outputs, purity and docs.",
            "application/json",
            move |_| {
                serde_json::to_string_pretty(&catalogue(&units))
                    .map_err(|e| ApiError::new(ApiErrorKind::Internal, e.to_string()))
            },
        )
    }

    /// One fingerprint per custom unit (built-ins are the engine's own code).
    fn unit_fingerprints(&self) -> impl Iterator<Item = Fingerprint> + '_ {
        self.units.custom_units().map(|u| Fingerprint {
            module: MODULE.into(),
            name: u.name().to_owned(),
            kind: "linked".into(),
            hash: u.fingerprint(),
        })
    }
}

impl EngineModule for RigModule {
    fn name(&self) -> &'static str {
        MODULE
    }

    fn resources(&self) -> Vec<ModuleResource> {
        vec![self.catalogue_resource()]
    }

    fn fingerprints(&self) -> Vec<Fingerprint> {
        self.unit_fingerprints().collect()
    }
}
