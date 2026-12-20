//! Material shader graphs (ADR-0386): per-pixel expression nodes that drive a material's inputs.
//! A [`ShaderGraph`] is checked and compiled into a [`ShaderProgram`]; the CPU runs it with
//! [`ShaderProgram::eval`] and the GPU runs the Slang the emitter writes from the same ops.

mod domain;
mod emit;
mod error;
mod eval;
mod format;
mod instance;
mod library;
pub mod noise;
mod ops;
mod program;
pub mod slang;
mod spec;
mod stage;
mod value;

pub use domain::{
    DOMAIN_ROWS, FOG_DENSITY, FOG_FAMILY, FogIn, SKY_FAMILY, ShaderDomain, SkyIn, UI_FAMILY, UiIn,
    domain_code_problem, equirect_dir, equirect_uv, scene_domain_code_problem,
};
pub use emit::{EMIT_VERSION, emit_slang, emit_stand_in_slang, slang_type};
pub use error::ShaderError;
pub use eval::{Driven, IDENTITY3, IDENTITY4, NoScene, SceneSource, ShaderIn, ShaderLight};
pub use format::ShaderGraph;
pub use instance::{
    INSTANCE_CUSTOM_OP, INSTANCE_CUSTOM_ROW, INSTANCE_FAMILY, INSTANCE_ROWS, InstanceParam,
    MAX_INSTANCE_PARAMS, instance_rows_of,
};
pub use library::material_library;
pub use program::{Arg, ArgKind, Drive, SceneReads, ShaderProgram, Step, is_node_name};
pub use slang::{
    ParamValue, SlangCompile, SlangHeader, SlangModule, SlangParam, SlangProblem, StandIn,
};
pub use spec::{Fallback, InSpec, OpSpec, OutSpec, PinTy, Res, Sel};
pub use stage::{
    LIGHT_DIFFUSE, LIGHT_SPECULAR, OffsetScaling, OffsetSpace, PIXEL_DEPTH_OFFSET, PIXEL_FOG,
    Stage, WORLD_POSITION_OFFSET, clamp_length, pixel_only_code,
};
pub use value::Value;

/// The folder holding `shader_lib.slang`, the helpers generated code imports (add it to the
/// include directories alongside the generated module's).
pub fn shader_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/shaders"))
}

/// The op `name` of the library.
pub fn op(name: &str) -> Option<&'static OpSpec> {
    ops::find(name)
}

/// Every op of the library, in palette order.
pub fn ops() -> &'static [OpSpec] {
    ops::all()
}
