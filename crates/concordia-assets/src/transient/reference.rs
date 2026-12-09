//! `TransientRef`: a transient asset's reference as the Engine API takes and returns it. Its own
//! schema keeps `AssetRef`'s, which describes what saved files may hold, free of transient ids.

use std::fmt;
use std::sync::OnceLock;

use concordia_core::transient::TransientId;
use concordia_reflect::{Primitive, Reflect, Shape, TypeInfo};
use serde::{Deserialize, Serialize};

use crate::reference::AssetRef;

/// JSON Schema pattern for transient references.
const PATTERN: &str = "^transient:(mesh|material|texture)/[1-9][0-9]*$";

/// A transient asset's reference, `"transient:<mesh|material|texture>/<n>"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TransientRef(pub TransientId);

impl From<TransientId> for TransientRef {
    fn from(id: TransientId) -> Self {
        Self(id)
    }
}

impl From<TransientRef> for AssetRef {
    fn from(r: TransientRef) -> Self {
        Self::Transient(r.0)
    }
}

impl fmt::Display for TransientRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl Reflect for TransientRef {
    fn type_info() -> &'static TypeInfo {
        static INFO: OnceLock<TypeInfo> = OnceLock::new();
        INFO.get_or_init(|| {
            let docs = "Transient asset reference: \"transient:<mesh|material|texture>/<n>\" (asset.transient_create; play world only, never saved).";
            let shape = Shape::Primitive(Primitive::Pattern(PATTERN));
            TypeInfo::named("TransientRef", "concordia_assets::TransientRef", docs, shape)
        })
    }
}
