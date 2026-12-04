//! The translate engine module: `translate.list|inspect|map|scaffold|verify|mark|oracle`
//! (MCP `translate_*`, CLI `concordia translate <verb>`).

use concordia_api::{EngineModule, MethodInfo};

use crate::methods::{
    TranslateInspect, TranslateList, TranslateMap, TranslateMark, TranslateOracle,
    TranslateScaffold, TranslateVerify,
};

/// Adds the `translate.*` methods. They read and write project files only; none needs an API key.
#[derive(Debug, Clone, Default)]
pub struct TranslateModule;

impl TranslateModule {
    /// The module.
    pub fn new() -> Self {
        Self
    }
}

impl EngineModule for TranslateModule {
    fn name(&self) -> &'static str {
        "translate"
    }

    fn methods(&self) -> Vec<MethodInfo> {
        vec![
            MethodInfo::of::<TranslateList>(),
            MethodInfo::of::<TranslateInspect>(),
            MethodInfo::of::<TranslateMap>(),
            MethodInfo::of::<TranslateScaffold>(),
            MethodInfo::of::<TranslateVerify>(),
            MethodInfo::of::<TranslateMark>(),
            MethodInfo::of::<TranslateOracle>(),
        ]
    }
}
