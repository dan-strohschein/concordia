//! Concordia's render hardware interface: backend-neutral types and the [`Device`] trait (ADR-0040).
//!
//! Resources are typed handles owned by the device. Work is recorded as data into a
//! [`CommandList`] and translated by the backend at [`Device::submit`], so the render graph and
//! tests can produce and inspect commands without a GPU. Shaders reach resources through one
//! bindless table per device and receive only [`BindlessIndex`]es (in push constants or buffers).

mod accel;
mod barrier;
mod caps;
mod command;
mod device;
mod error;
mod format;
mod handle;
mod pipeline;
mod resource;
mod slots;
mod surface;
mod temporal;

pub mod check;
#[cfg(feature = "conformance")]
pub mod conformance;
pub mod transfer;

pub use accel::{
    ACCEL_CAPACITY, AccelDesc, AccelInstance, TriangleGeometry, validate as validate_accel,
};
pub use barrier::{Access, AccessFlags, BufferBarrier, Layout, Stages, TextureBarrier};
pub use caps::{
    Backend, CapsMask, Requirement, RhiCaps, SampleCount, TimestampGranularity, UnknownBackend,
};
pub use command::{
    ClearValue, ColorAttachment, Command, CommandList, DRAW_INDEXED_INDIRECT_BYTES,
    DRAW_INDIRECT_BYTES, DepthAttachment, DepthResolve, DepthResolveTarget, LoadOp,
    MAX_DISPATCH_GROUPS, MAX_MESH_TASK_GROUPS, MAX_MESH_TASK_GROUPS_TOTAL, MAX_PUSH_CONSTANTS,
    Rect, RenderPassDesc, StoreOp, TextureOrigin, TimerScope, Viewport, dispatch_rows,
};
pub use device::{Device, QueueKind, Submit};

/// Creates a device on first use (a module that owns one: the renderer, the path tracer, cloth).
pub type DeviceFactory =
    std::sync::Arc<dyn Fn() -> Result<Box<dyn Device>, RhiError> + Send + Sync>;
pub use error::RhiError;
pub use format::Format;
pub use handle::{
    AccelerationStructure, BindlessIndex, Buffer, Heap, Pipeline, Surface, TemporalScaler, Texture,
    Timeline,
};
pub use pipeline::{
    BlendFactor, BlendFactors, BlendMode, BlendOp, ColorWrites, CompareOp, ComputePipelineDesc,
    CullMode, DepthState, GraphicsPipelineDesc, MAX_MESH_PAYLOAD_BYTES, MAX_MESH_STAGE_THREADS,
    MeshPipelineDesc, MeshStage, ObjectStage, ShaderSource, StaticSampler, pipeline_targets,
};
pub use resource::{
    BINDLESS_3D_CAPACITY, BufferDesc, BufferUsage, HeapDesc, MAX_TEXTURE_3D_DIM, MemoryLocation,
    TextureDesc, TextureDimension, TextureUsage,
};
pub use slots::Slots;
pub use surface::{
    GpuTimeCallback, GpuTiming, Present, PresentedCallback, ScopeTime, SurfaceTarget,
};
pub use temporal::{TemporalScale, TemporalScalerDesc};
