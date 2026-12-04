//! The interchange v1 types: engine-neutral, reflected, the same on the JSON wire and in RON.

pub mod anim;
pub mod coords;
pub mod document;
pub mod light;
pub mod material;
pub mod physics;
pub mod project;
pub mod scene;
pub mod script;
pub mod terrain;

pub use anim::{
    IxAnimCondition, IxAnimController, IxAnimLayer, IxAnimParameter, IxAnimParameterKind,
    IxAnimState, IxAnimTransition, IxAnimation, IxAnimatorRef, IxBlendChild, IxCompare, IxMotion,
    IxSkeleton,
};
pub use coords::{Axis, Handedness, IxCoordSys, IxTrs};
pub use document::{IxAsset, IxAssetKind, IxDocument, IxMeshRef, IxSource};
pub use light::{IxCamera, IxLight, IxLightIntensity, IxLightKind, IxLightUnit, IxProjection};
pub use material::{
    IxAlphaMode, IxClearcoat, IxFallback, IxMaterial, IxPbr, IxTexture, IxTextureRef, IxTriplanar,
    IxUvTransform,
};
pub use physics::{
    IxBody, IxBodyKind, IxCollider, IxCombine, IxPhysicsMaterial, IxPhysicsSettings, IxShape,
    IxShapeAxis,
};
pub use project::{
    IxAspect, IxInputAction, IxInputBinding, IxInventoryCategory, IxInventoryItem, IxMapStatus,
    IxModifier, IxMouseButton, IxStretch, IxUiScaling,
};
pub use scene::{
    IxComponent, IxComponentRemoval, IxNode, IxOverride, IxPrefab, IxPrefabInstance, IxScene,
};
pub use script::{IxBehaviorTrace, IxScriptLanguage, IxScriptRef, IxTraceFrame, IxTraceSample};
pub use terrain::{IxTerrain, IxTerrainGrid, IxTerrainLayer};
