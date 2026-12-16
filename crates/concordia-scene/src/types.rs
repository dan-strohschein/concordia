//! Component type lookups for reading documents: the registry itself, or a copy of its component
//! builders (M21 21.41) that a play world keeps, so prefabs and scenes can be read while the sim
//! runs without the engine's registry.

use std::collections::BTreeMap;

use concordia_reflect::{JsonBuilder, TypeRegistry};
use concordia_terra::ReflectComponent;

/// Where a reader finds component types by name.
pub trait ComponentTypes {
    /// The builder of registered component `name`.
    fn component(&self, name: &str) -> Option<JsonBuilder>;
    /// Every component name (for suggestions).
    fn component_names(&self) -> Vec<&str>;
}

impl ComponentTypes for TypeRegistry {
    fn component(&self, name: &str) -> Option<JsonBuilder> {
        self.get_by_name(name)
            .filter(|r| r.data::<ReflectComponent>().is_some())
            .map(|r| r.json_builder())
    }

    fn component_names(&self) -> Vec<&str> {
        self.names()
            .filter(|n| self.component(n).is_some())
            .collect()
    }
}

/// A copy of a registry's component builders, by name (cheap: one handle per component).
#[derive(Debug, Clone, Default)]
pub struct ComponentCatalog(BTreeMap<&'static str, JsonBuilder>);

impl ComponentCatalog {
    /// The components `registry` has now.
    pub fn of(registry: &TypeRegistry) -> Self {
        Self(
            registry
                .names()
                .filter_map(|n| Some((n, registry.component(n)?)))
                .collect(),
        )
    }
}

impl ComponentTypes for ComponentCatalog {
    fn component(&self, name: &str) -> Option<JsonBuilder> {
        self.0.get(name).copied()
    }

    fn component_names(&self) -> Vec<&str> {
        self.0.keys().copied().collect()
    }
}
