//! Render components: defined in `concordia-render-types` (shared with the path tracer).

pub use concordia_render_types::{
    AmbientLight, AmbientSource, AutoExposure, Billboard, Bloom, Camera, Decal, DecalDistanceFade,
    DepthOfField, DirectionalLight, DofError, Environment, Exposure, ExposureMode, Facing, Fog,
    FogFalloff, FogShape, FogVolume, Grading, HeightFog, HorizontalAlign, Lens, LightScales,
    LodBias, Metering, MotionBlur, MotionBlurError, Msaa, NoDecals, PointLight, Projection, Sensor,
    SpotLight, TextRender, Tonemap,
};

/// The mode index `tonemap.slang` switches on.
pub(crate) fn tonemap_shader_mode(tonemap: Tonemap) -> u32 {
    match tonemap {
        Tonemap::AgX => 0,
        Tonemap::KhronosPbrNeutral => 1,
        Tonemap::AcesFitted => 2,
        Tonemap::Linear => 3,
    }
}
