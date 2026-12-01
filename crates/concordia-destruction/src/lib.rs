//! Destruction at runtime (M8 8.3): a fractured breakable is one Jolt body until impacts strain
//! its bonds past their strength; then it splits into its connected parts, deterministically.

pub mod cache;
mod cache_methods;
mod caching;
mod cloth;
mod components;
mod debug;
mod error;
mod fields;
mod looks;
mod methods;
mod module;
mod prepared;
mod preview;
mod source;
mod system;

pub use cache_methods::{
    CacheExportParams, CacheKeyResult, CachePlayParams, CachePlayResult, CacheRebuildParams,
    CacheRecordAction, CacheRecordParams, CacheRecordResult, DestructionExport, DestructionPlay,
    DestructionRebuild, DestructionRecord,
};
pub use cloth::ClothPushes;
pub use components::{
    Absorbed, AbsorbedBlow, Breakable, BrokenBondBurst, DebrisAge, Fragment, Played,
    SmallDebrisBurst,
};
pub use debug::{strain_color, strength_color};
pub use error::DestructionError;
pub use fields::{Falloff, Field, FieldAge, FieldEffect, FieldShape};
pub use methods::{
    ApplyStrainParams, BondsResult, CrumbleParams, DestructionApplyStrain, DestructionCrumble,
};
pub use module::DestructionModule;
pub use preview::{DestructionPreview, PreviewParams, PreviewResult};
pub use source::{BreakableSource, Loaded, MemorySource, PieceLooks};
pub use system::{
    BURST_MOTION_PARAMS, BreakBurst, DebrisBurst, DestructionSettings, destruction_system,
};
