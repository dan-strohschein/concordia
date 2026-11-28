//! `ClothModule`: the `[cloth]` engine module.

use concordia_api::{EngineModule, MethodInfo};

use crate::{ClothCreate, ClothInspect, ClothSetMap};

/// Serves `cloth.create`, `cloth.inspect` and `cloth.set_map`; enabled by `[cloth]` (needs `[assets]`).
#[derive(Debug, Clone, Copy, Default)]
pub struct ClothModule;

impl EngineModule for ClothModule {
    fn name(&self) -> &'static str {
        "cloth"
    }

    fn methods(&self) -> Vec<MethodInfo> {
        vec![
            MethodInfo::of::<ClothCreate>(),
            MethodInfo::of::<ClothInspect>(),
            MethodInfo::of::<ClothSetMap>(),
        ]
    }
}
