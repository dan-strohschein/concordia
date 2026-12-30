//! The recording test backend: a [`Device`] wrapper that forwards everything to a real device and
//! counts host waits (`wait_idle`, `wait_timeline`, `read_buffer`) and submits, so a test can
//! assert that a frame path never blocks on the GPU (M11 11.6), and the pipelines made and
//! destroyed, so a test can assert that reloads don't leak them.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use concordia_rhi::{
    BindlessIndex, Buffer, BufferDesc, ComputePipelineDesc, Device, Format, GpuTimeCallback,
    GraphicsPipelineDesc, Heap, HeapDesc, MeshPipelineDesc, Pipeline, Present, RhiCaps, RhiError,
    Submit, Surface, SurfaceTarget, TemporalScaler, TemporalScalerDesc, Texture, TextureDesc,
    Timeline,
};

/// A device that counts what the host waits for.
pub struct RecordingDevice {
    inner: Arc<dyn Device>,
    waits: AtomicU64,
    submits: AtomicU64,
    pipelines_made: AtomicU64,
    pipelines_destroyed: AtomicU64,
    min_display: std::sync::Mutex<Option<Duration>>,
}

impl std::fmt::Debug for RecordingDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecordingDevice")
            .field("waits", &self.host_waits())
            .field("submits", &self.submits())
            .field("live_pipelines", &self.live_pipelines())
            .finish()
    }
}

impl RecordingDevice {
    /// Wraps `inner`.
    pub fn new(inner: Arc<dyn Device>) -> Self {
        Self {
            inner,
            waits: AtomicU64::new(0),
            submits: AtomicU64::new(0),
            pipelines_made: AtomicU64::new(0),
            pipelines_destroyed: AtomicU64::new(0),
            min_display: Default::default(),
        }
    }

    /// Host waits so far: `wait_idle`, `wait_timeline` and `read_buffer` calls.
    pub fn host_waits(&self) -> u64 {
        self.waits.load(Ordering::SeqCst)
    }

    /// The last present's `min_display`.
    pub fn min_display(&self) -> Option<Duration> {
        *self.min_display.lock().expect("not poisoned")
    }

    /// Submits so far.
    pub fn submits(&self) -> u64 {
        self.submits.load(Ordering::SeqCst)
    }

    /// Pipelines made and not yet destroyed through this device.
    pub fn live_pipelines(&self) -> u64 {
        self.pipelines_made
            .load(Ordering::SeqCst)
            .saturating_sub(self.pipelines_destroyed.load(Ordering::SeqCst))
    }

    /// Zeroes the wait and submit counts (pipeline counts are kept: they track live objects).
    pub fn reset(&self) {
        self.waits.store(0, Ordering::SeqCst);
        self.submits.store(0, Ordering::SeqCst);
    }

    fn made(&self, made: Result<Pipeline, RhiError>) -> Result<Pipeline, RhiError> {
        if made.is_ok() {
            self.pipelines_made.fetch_add(1, Ordering::SeqCst);
        }
        made
    }

    fn wait(&self) {
        self.waits.fetch_add(1, Ordering::SeqCst);
    }
}

impl Device for RecordingDevice {
    fn caps(&self) -> &RhiCaps {
        self.inner.caps()
    }
    fn allocated_bytes(&self) -> Option<u64> {
        self.inner.allocated_bytes()
    }
    fn create_buffer(&self, desc: &BufferDesc) -> Result<Buffer, RhiError> {
        self.inner.create_buffer(desc)
    }
    fn create_texture(&self, desc: &TextureDesc) -> Result<Texture, RhiError> {
        self.inner.create_texture(desc)
    }
    fn create_heap(&self, desc: &HeapDesc) -> Result<Heap, RhiError> {
        self.inner.create_heap(desc)
    }
    fn texture_heap_footprint(&self, desc: &TextureDesc) -> Result<(u64, u64), RhiError> {
        self.inner.texture_heap_footprint(desc)
    }
    fn create_placed_texture(
        &self,
        heap: Heap,
        offset: u64,
        desc: &TextureDesc,
    ) -> Result<Texture, RhiError> {
        self.inner.create_placed_texture(heap, offset, desc)
    }
    fn create_compute_pipeline(&self, desc: &ComputePipelineDesc) -> Result<Pipeline, RhiError> {
        self.made(self.inner.create_compute_pipeline(desc))
    }
    fn create_graphics_pipeline(&self, desc: &GraphicsPipelineDesc) -> Result<Pipeline, RhiError> {
        self.made(self.inner.create_graphics_pipeline(desc))
    }
    fn create_mesh_pipeline(&self, desc: &MeshPipelineDesc) -> Result<Pipeline, RhiError> {
        self.made(self.inner.create_mesh_pipeline(desc))
    }
    fn write_buffer(&self, buffer: Buffer, offset: u64, data: &[u8]) -> Result<(), RhiError> {
        self.inner.write_buffer(buffer, offset, data)
    }
    fn read_buffer(&self, buffer: Buffer, offset: u64, len: u64) -> Result<Vec<u8>, RhiError> {
        self.wait();
        self.inner.read_buffer(buffer, offset, len)
    }
    fn buffer_index(&self, buffer: Buffer) -> Result<BindlessIndex, RhiError> {
        self.inner.buffer_index(buffer)
    }
    fn build_acceleration_structure(
        &self,
        desc: &concordia_rhi::AccelDesc<'_>,
        label: &str,
    ) -> Result<concordia_rhi::AccelerationStructure, RhiError> {
        self.inner.build_acceleration_structure(desc, label)
    }
    fn accel_index(
        &self,
        accel: concordia_rhi::AccelerationStructure,
    ) -> Result<BindlessIndex, RhiError> {
        self.inner.accel_index(accel)
    }
    fn destroy_acceleration_structure(&self, accel: concordia_rhi::AccelerationStructure) {
        self.inner.destroy_acceleration_structure(accel);
    }
    fn texture_index(&self, texture: Texture) -> Result<BindlessIndex, RhiError> {
        self.inner.texture_index(texture)
    }
    fn create_timeline(&self, initial: u64) -> Result<Timeline, RhiError> {
        self.inner.create_timeline(initial)
    }
    fn timeline_value(&self, timeline: Timeline) -> Result<u64, RhiError> {
        self.inner.timeline_value(timeline)
    }
    fn wait_timeline(
        &self,
        timeline: Timeline,
        value: u64,
        timeout: Duration,
    ) -> Result<bool, RhiError> {
        self.wait();
        self.inner.wait_timeline(timeline, value, timeout)
    }
    fn submit(&self, submit: Submit<'_>) -> Result<(), RhiError> {
        self.submits.fetch_add(1, Ordering::SeqCst);
        self.inner.submit(submit)
    }
    fn submit_timed(
        &self,
        submit: Submit<'_>,
        on_gpu_time: GpuTimeCallback,
    ) -> Result<(), RhiError> {
        self.submits.fetch_add(1, Ordering::SeqCst);
        self.inner.submit_timed(submit, on_gpu_time)
    }
    fn create_temporal_scaler(
        &self,
        desc: &TemporalScalerDesc,
    ) -> Result<TemporalScaler, RhiError> {
        self.inner.create_temporal_scaler(desc)
    }
    fn destroy_temporal_scaler(&self, scaler: TemporalScaler) {
        self.inner.destroy_temporal_scaler(scaler);
    }
    fn wait_idle(&self) -> Result<(), RhiError> {
        self.wait();
        self.inner.wait_idle()
    }
    fn destroy_buffer(&self, buffer: Buffer) {
        self.inner.destroy_buffer(buffer);
    }
    fn destroy_texture(&self, texture: Texture) {
        self.inner.destroy_texture(texture);
    }
    fn destroy_heap(&self, heap: Heap) {
        self.inner.destroy_heap(heap);
    }
    fn destroy_pipeline(&self, pipeline: Pipeline) {
        self.pipelines_destroyed.fetch_add(1, Ordering::SeqCst);
        self.inner.destroy_pipeline(pipeline);
    }
    unsafe fn create_surface(
        &self,
        target: SurfaceTarget,
        format: Format,
    ) -> Result<Surface, RhiError> {
        // SAFETY: the caller upholds `create_surface`'s contract for the wrapped device.
        unsafe { self.inner.create_surface(target, format) }
    }
    fn set_surface_frames(&self, surface: Surface, frames: u32) -> Result<(), RhiError> {
        self.inner.set_surface_frames(surface, frames)
    }
    fn acquire(
        &self,
        surface: Surface,
        width: u32,
        height: u32,
    ) -> Result<Option<Texture>, RhiError> {
        self.inner.acquire(surface, width, height)
    }
    fn present(&self, surface: Surface, present: Present<'_>) -> Result<(), RhiError> {
        *self.min_display.lock().expect("not poisoned") = present.min_display;
        self.inner.present(surface, present)
    }
    fn destroy_surface(&self, surface: Surface) {
        self.inner.destroy_surface(surface);
    }
}
