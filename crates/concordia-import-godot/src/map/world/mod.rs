//! World systems (M5 5.6): navigation, UI, audio, particles, the environment and data
//! resources, mapped onto interchange 1.2.

use std::sync::Arc;

use super::project_mapper::ProjectMapper;
use super::registry::NodeMapper;

/// The node mappers 5.6 registers.
pub(crate) fn node_mappers() -> Vec<Arc<dyn NodeMapper>> {
    Vec::new()
}

/// The project mappers 5.6 registers.
pub(crate) fn project_mappers() -> Vec<Arc<dyn ProjectMapper>> {
    Vec::new()
}
