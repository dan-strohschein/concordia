//! Node mappers by name: the table says which applies to a type, and later steps (5.5, 5.6)
//! register theirs without editing this code.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::mappers;
use super::view::{MappedNode, NodeView};

/// Maps the properties one table entry names onto interchange data.
pub trait NodeMapper: Send + Sync {
    /// The name `nodes.ron`'s `mapper` field uses.
    fn name(&self) -> &'static str;
    /// Reads `node`'s properties into `out` (problems become notes, never panics).
    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode);
}

/// The registered mappers.
#[derive(Clone, Default)]
pub struct MapperRegistry {
    mappers: BTreeMap<&'static str, Arc<dyn NodeMapper>>,
}

impl std::fmt::Debug for MapperRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.mappers.keys()).finish()
    }
}

impl MapperRegistry {
    /// The mappers 5.4 ships: nodes, meshes, lights, cameras, bodies, areas and shapes.
    pub fn standard() -> Self {
        mappers::standard()
            .into_iter()
            .fold(Self::default(), Self::with)
    }

    /// Adds a mapper (one with the same name is replaced).
    pub fn with(mut self, mapper: Arc<dyn NodeMapper>) -> Self {
        self.mappers.insert(mapper.name(), mapper);
        self
    }

    /// The mapper named `name`.
    pub fn get(&self, name: &str) -> Option<&Arc<dyn NodeMapper>> {
        self.mappers.get(name)
    }

    /// The registered names.
    pub fn names(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.mappers.keys().copied()
    }
}
