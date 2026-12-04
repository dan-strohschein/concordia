//! The `translate.*` methods.

mod blueprint;
mod files;
mod inspect;
mod mark;
mod oracle;
mod verify;

pub use inspect::{
    ScaffoldFile, ScaffoldSuite, TranslateInspect, TranslateInspectParams, TranslateInspectResult,
    TranslateList, TranslateListParams, TranslateListResult, TranslateMap, TranslateMapParams,
    TranslateMapResult, TranslateScaffold, TranslateScaffoldParams, TranslateScaffoldResult,
    UnitSummary,
};
pub(crate) use mark::check_binding;
pub use mark::{TranslateMark, TranslateMarkParams, TranslateMarkResult};
pub use oracle::{
    BaselineRequest, TraceRequest, TranslateOracle, TranslateOracleParams, TranslateOracleResult,
};
pub use verify::{
    AssertionDiff, SuiteParity, TranslateVerify, TranslateVerifyParams, TranslateVerifyResult,
};
