//! The device: creates resources and pipelines, submits command lists.

use std::time::Duration;

use crate::caps::RhiCaps;
use crate::command::CommandList;
use crate::error::RhiError;
use crate::handle::{BindlessIndex, Buffer, Heap, Pipeline, TemporalScaler, Texture, Timeline};
use crate::pipeline::{ComputePipelineDesc, GraphicsPipelineDesc, MeshPipelineDesc};
use crate::resource::{BufferDesc, HeapDesc, TextureDesc};

/// Which hardware queue runs a submission (M1 runs everything on `Graphics`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QueueKind {
    /// Graphics and everything else.
    Graphics,
    /// Async compute.
    Compute,
    /// Copies.
    Transfer,
}

/// One submission: commands plus timeline waits and signals.
#[derive(Debug, Clone, Copy)]
pub struct Submit<'a> {
    /// Queue.
    pub queue: QueueKind,
    /// Commands (validated before translation).
    pub commands: &'a CommandList,
    /// Wait for each timeline to reach its value first.
    pub wait: &'a [(Timeline, u64)],
    /// Signal each timeline to its value when done.
    pub signal: &'a [(Timeline, u64)],
}

/// A GPU device. Object-safe so the conformance suite runs against any backend.
pub trait Device: Send + Sync {
    /// Capabilities.
    fn caps(&self) -> &RhiCaps;
    /// GPU memory this device currently has allocated, in bytes, if the backend can tell.
    fn allocated_bytes(&self) -> Option<u64> {
        None
    }
    /// Creates a buffer.
    fn create_buffer(&self, desc: &BufferDesc) -> Result<Buffer, RhiError>;
    /// Creates a texture.
    fn create_texture(&self, desc: &TextureDesc) -> Result<Texture, RhiError>;
    /// Creates memory for placed textures.
    fn create_heap(&self, desc: &HeapDesc) -> Result<Heap, RhiError>;
    /// Size and alignment a texture needs inside a heap.
    fn texture_heap_footprint(&self, desc: &TextureDesc) -> Result<(u64, u64), RhiError>;
    /// Creates a texture at `offset` in `heap` (it may alias other placed textures).
    fn create_placed_texture(
        &self,
        heap: Heap,
        offset: u64,
        desc: &TextureDesc,
    ) -> Result<Texture, RhiError>;
    /// Creates a compute pipeline.
    fn create_compute_pipeline(&self, desc: &ComputePipelineDesc) -> Result<Pipeline, RhiError>;
    /// Creates a graphics pipeline.
    fn create_graphics_pipeline(&self, desc: &GraphicsPipelineDesc) -> Result<Pipeline, RhiError>;
    /// Creates a mesh pipeline, or `Unsupported` unless `caps().mesh_shaders`.
    fn create_mesh_pipeline(&self, desc: &MeshPipelineDesc) -> Result<Pipeline, RhiError>;
    /// Writes CPU data into an `Upload` or `Readback` buffer.
    fn write_buffer(&self, buffer: Buffer, offset: u64, data: &[u8]) -> Result<(), RhiError>;
    /// [`Self::write_buffer`] of `len` bytes that `fill` writes, in place where the device can (what
    /// they held before is unspecified; `fill` must not call the device).
    fn fill_buffer(
        &self,
        buffer: Buffer,
        offset: u64,
        len: usize,
        fill: &mut dyn FnMut(&mut [u8]),
    ) -> Result<(), RhiError> {
        let mut bytes = vec![0; len];
        fill(&mut bytes);
        self.write_buffer(buffer, offset, &bytes)
    }
    /// Reads a CPU-visible buffer (wait for the GPU first).
    fn read_buffer(&self, buffer: Buffer, offset: u64, len: u64) -> Result<Vec<u8>, RhiError>;
    /// The bindless slot of a buffer created with `BufferUsage::BINDLESS`.
    fn buffer_index(&self, buffer: Buffer) -> Result<BindlessIndex, RhiError>;
    /// Builds an acceleration structure, finished before any work submitted after it runs; `Unsupported` unless
    /// `caps().ray_tracing`.
    fn build_acceleration_structure(
        &self,
        desc: &crate::AccelDesc<'_>,
        label: &str,
    ) -> Result<crate::AccelerationStructure, RhiError> {
        let _ = (desc, label);
        Err(RhiError::Unsupported("acceleration structures".into()))
    }

    /// The bindless slot of a top-level acceleration structure (`raytracing.slang`'s `g_accels`;
    /// shaders trace top levels, and Vulkan gives bottom levels no slot).
    fn accel_index(&self, accel: crate::AccelerationStructure) -> Result<BindlessIndex, RhiError> {
        let _ = accel;
        Err(RhiError::Unsupported("acceleration structures".into()))
    }

    /// Frees an acceleration structure (top levels holding it must be destroyed first).
    fn destroy_acceleration_structure(&self, accel: crate::AccelerationStructure) {
        let _ = accel;
    }

    /// The bindless slot of a texture created with `TextureUsage::BINDLESS`.
    fn texture_index(&self, texture: Texture) -> Result<BindlessIndex, RhiError>;
    /// Creates a timeline at `initial`.
    fn create_timeline(&self, initial: u64) -> Result<Timeline, RhiError>;
    /// The timeline's completed value.
    fn timeline_value(&self, timeline: Timeline) -> Result<u64, RhiError>;
    /// Blocks until the timeline reaches `value` (false on timeout).
    fn wait_timeline(
        &self,
        timeline: Timeline,
        value: u64,
        timeout: Duration,
    ) -> Result<bool, RhiError>;
    /// Validates and submits work.
    fn submit(&self, submit: Submit<'_>) -> Result<(), RhiError>;
    /// [`Device::submit`], reporting the submission's GPU timing once it completes; backends
    /// that cannot measure it report an empty [`crate::GpuTiming`] right away.
    fn submit_timed(
        &self,
        submit: Submit<'_>,
        on_gpu_time: crate::GpuTimeCallback,
    ) -> Result<(), RhiError> {
        self.submit(submit)?;
        on_gpu_time(crate::GpuTiming::default());
        Ok(())
    }
    /// Creates a temporal scaler, or `Unsupported` unless the device has one
    /// (`caps().metalfx_temporal` on Metal).
    fn create_temporal_scaler(
        &self,
        desc: &crate::TemporalScalerDesc,
    ) -> Result<TemporalScaler, RhiError> {
        desc.validate()?;
        Err(RhiError::Unsupported(
            "this device has no temporal scaler".into(),
        ))
    }
    /// Releases a temporal scaler once the GPU is done with it.
    fn destroy_temporal_scaler(&self, _scaler: TemporalScaler) {}
    /// Blocks until all submitted work finished.
    fn wait_idle(&self) -> Result<(), RhiError>;
    /// Releases a buffer once the GPU is done with it.
    fn destroy_buffer(&self, buffer: Buffer);
    /// Releases a texture once the GPU is done with it.
    fn destroy_texture(&self, texture: Texture);
    /// Releases a heap once the GPU is done with it (its placed textures must be destroyed first).
    fn destroy_heap(&self, heap: Heap);
    /// Releases a pipeline once the GPU is done with it (work already submitted may still use it).
    fn destroy_pipeline(&self, pipeline: Pipeline);
    /// Wraps a native window layer for presenting in `format`.
    ///
    /// # Safety
    /// The native object behind `target` must stay alive until [`Device::destroy_surface`].
    unsafe fn create_surface(
        &self,
        target: crate::SurfaceTarget,
        format: crate::Format,
    ) -> Result<crate::Surface, RhiError>;
    /// Lets the CPU run `frames` presented frames ahead of the GPU on `surface`: a backend that
    /// chooses its image count keeps one more than that. Others ignore it.
    fn set_surface_frames(&self, _surface: crate::Surface, _frames: u32) -> Result<(), RhiError> {
        Ok(())
    }
    /// The surface's next image as a render-target texture, sized `width`×`height` pixels; `None`
    /// when every image is still in use (skip the frame). One image at a time: present it before
    /// acquiring again.
    fn acquire(
        &self,
        surface: crate::Surface,
        width: u32,
        height: u32,
    ) -> Result<Option<Texture>, RhiError>;
    /// Submits the commands (which draw into the acquired image), signals the timelines when
    /// they finish, and presents the image; its texture handle is released.
    fn present(&self, surface: crate::Surface, present: crate::Present<'_>)
    -> Result<(), RhiError>;
    /// Releases a surface (and any image still acquired from it).
    fn destroy_surface(&self, surface: crate::Surface);
}
