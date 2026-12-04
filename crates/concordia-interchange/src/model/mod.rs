//! The interchange v1 types: engine-neutral, reflected, the same on the JSON wire and in RON.

pub mod anim;
pub mod coords;
pub mod document;
pub mod light;
pub mod material;
pub mod physics;
pub mod scene;
pub mod script;
pub mod terrain;

pub use anim::{
    ANIMATION_REF_KIND, IxAnimCondition, IxAnimController, IxAnimGraph, IxAnimLayer,
    IxAnimParameter, IxAnimParameterKind, IxAnimState, IxAnimTransition, IxAnimation,
    IxAnimatorRef, IxBlendChild, IxBoneSamples, IxCompare, IxMotion, IxRig, IxSampledClip,
    IxSkeleton,
};
pub use coords::{Axis, Handedness, IxCoordSys, IxTrs};
pub use document::{IxAsset, IxAssetKind, IxDocument, IxMeshRef, IxSource};
pub use light::{IxCamera, IxLight, IxLightIntensity, IxLightKind, IxLightUnit, IxProjection};
pub use material::{
    IxAlphaMode, IxClearcoat, IxFallback, IxMaterial, IxPbr, IxTexture, IxTextureRef, IxUvTransform,
};
pub use physics::{
    IxBody, IxBodyKind, IxCollider, IxCombine, IxPhysicsMaterial, IxPhysicsSettings, IxShape,
    IxShapeAxis,
};
pub use scene::{
    IxComponent, IxComponentRemoval, IxNode, IxOverride, IxPrefab, IxPrefabInstance, IxScene,
};
pub use script::{IxBehaviorTrace, IxScriptLanguage, IxScriptRef, IxTraceFrame, IxTraceSample};
pub use terrain::{IxTerrain, IxTerrainLayer};
