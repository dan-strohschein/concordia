//! Render components: defined in `concordia-render-types` (shared with the path tracer).

pub use concordia_render_types::{
    AmbientLight, AmbientSource, AutoExposure, Billboard, Bloom, Camera, Decal, DecalDistanceFade,
    DepthOfField, DirectionalLight, DofError, Environment, Exposure, ExposureMode, Facing, Fog,
    FogFalloff, FogShape, FogVolume, Grading, HeightFog, HorizontalAlign, Lens, LightScales,
    LodBias, Metering, MotionBlur, MotionBlurError, Msaa, NoDecals, PointLight, Projection, Sensor,
    SpotLight, TextRender, Tonemap,
};

/// The mode index `tonemap.slang` switches on; the filmic white point rides in the top 16 bits
/// as a half float.
pub(crate) fn tonemap_shader_mode(tonemap: Tonemap) -> u32 {
    match tonemap {
        Tonemap::AgX => 0,
        Tonemap::KhronosPbrNeutral => 1,
        Tonemap::AcesFitted => 2,
        Tonemap::Linear => 3,
        Tonemap::Filmic { white } => {
            let white = concordia_render_types::tonemap::filmic_white(white);
            4 | u32::from(half::f16::from_f32(white).to_bits()) << 16
        }
    }
}
