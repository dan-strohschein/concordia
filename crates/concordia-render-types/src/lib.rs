//! The render vocabulary shared by the GPU renderer (`concordia-render`) and the reference path
//! tracer (`concordia-pathtrace`): reflected render components, photometric units and the CPU
//! tone-mapping, exposure, bloom, depth-of-field, grading, motion blur and lens references; and
//! billboards and 3D text as draws (M21 21.19). No GPU types or dependencies (ADR-0101).

mod ambient;
pub mod billboard;
pub mod bloom;
mod camera;
mod components;
mod cull_bounds;
mod decal;
pub mod dof;
pub mod equirect;
pub mod exposure;
mod fog;
mod fog_volume;
pub mod generated;
pub mod grading;
mod height_fog;
pub mod lens;
pub mod mesh_lod;
pub mod motion_blur;
mod representation;
pub mod settings;
mod shadow_settings;
pub mod sprite;
pub mod ssao;
pub mod tonemap;
mod units;

pub use ambient::{AmbientLight, AmbientSource, Sh9, lower_hemisphere_sh, uniform_sh};
pub use billboard::{
    Billboard, Facing, HorizontalAlign, MAX_TEXT_OUTLINE_PX, TextOutline3d, TextRender,
};
pub use bloom::{Bloom, BloomBlend, BloomError};
pub use camera::{ProjectionError, pick_camera, view_matrix};
pub use components::{
    Camera, DirectionalLight, Environment, INVERSE_SQUARE, LightScales, Msaa, PointLight,
    Projection, SpotLight, Tonemap,
};
pub use cull_bounds::CullBounds;
pub use decal::{DECAL_ROWS, Decal, DecalDistanceFade, DecalProjector, MAX_DECAL_SIZE, NoDecals};
pub use dof::{DepthOfField, DofError, Sensor};
pub use exposure::{
    AutoExposure, EXPOSURE_CALIBRATION, Exposure, ExposureError, ExposureMode, Metering,
    ev100_displaying_one, ev100_from_camera,
};
pub use fog::Fog;
pub use fog_volume::{
    FOG_VOLUME_ROWS, FogShape, FogVolume, FogVolumePlacement, FogVolumePoint, MAX_FOG_VOLUME_SIZE,
};
pub use grading::{ColorCorrection, DisplayAdjustment, Grading, GradingError, WhiteBalance};
pub use height_fog::{FogFalloff, FogSample, HeightFog, volumetric_fog};
pub use lens::{ChromaticAberration, Grain, Lens, LensDirt, LensError, Vignette};
pub use mesh_lod::{DEFAULT_LOD_THRESHOLD, LodBias, LodView, SizeCut};
pub use motion_blur::{MotionBlur, MotionBlurError};
pub use representation::{Representation, RepresentationError};
pub use shadow_settings::{
    CascadeDistribution, CascadeSettings, LOCAL_SHADOW_NEAR, LocalShadowSettings, MAX_SPOT_FOV,
    PcfKernel, exponent_splits, near_reach, practical_splits,
};
pub use ssao::AmbientOcclusion;
pub use units::{SpotCone, candela, distance_window, distance_window_pow, lumens};

/// Registers the render components (`RenderModule` does this in a project; hosts without the
/// renderer, like the path tracer's tests, call it directly).
pub fn register_components(
    registry: &mut concordia_reflect::TypeRegistry,
) -> Result<(), concordia_reflect::RegistryError> {
    concordia_terra::register_component::<Camera>(registry)?;
    concordia_terra::register_component::<DirectionalLight>(registry)?;
    concordia_terra::register_component::<PointLight>(registry)?;
    concordia_terra::register_component::<SpotLight>(registry)?;
    concordia_terra::register_component::<Environment>(registry)?;
    concordia_terra::register_component::<Fog>(registry)?;
    concordia_terra::register_component::<HeightFog>(registry)?;
    concordia_terra::register_component::<FogVolume>(registry)?;
    concordia_terra::register_component::<Billboard>(registry)?;
    concordia_terra::register_component::<TextRender>(registry)?;
    concordia_terra::register_component::<Decal>(registry)?;
    concordia_terra::register_component::<NoDecals>(registry)?;
    concordia_terra::register_component::<LodBias>(registry)?;
    concordia_terra::register_component::<CullBounds>(registry)
}

/// Registers every type a project with `[render]` has: [`register_components`] and
/// [`Representation`].
pub fn register_types(
    registry: &mut concordia_reflect::TypeRegistry,
) -> Result<(), concordia_reflect::RegistryError> {
    register_components(registry)?;
    concordia_terra::register_component::<Representation>(registry)
}
