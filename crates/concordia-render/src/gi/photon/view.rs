//! Photon's debug views (M9 9.9b): the surface cache, its cards, the global distance field and
//! (M9 9.9c) the radiance cache, drawn by `gi.view` (`shaders/gi_view.slang`) at half resolution
//! into a texture the forward pass shows in the `surface_cache`, `cards`, `distance_fields` and
//! `radiance_cache` view modes.

use std::num::NonZeroU32;

use concordia_rhi::{Command, Device, Pipeline, Texture, TextureDesc};
use concordia_shaders::ShaderCompiler;

use super::gather::{GATHER, GATHER_USAGE, GiScreen, screen_rows};
use super::tracer::TraceScene;
use crate::RenderError;
use crate::gi::Slot;
use crate::pipelines::compute_pipeline;
use crate::view_mode::GiView;

/// Threads per group.
const GROUP: u32 = 64;

/// One frame's view pass: its commands and the target it writes (with whether it is new).
pub(crate) struct ViewWork {
    pub commands: Vec<Command>,
    pub target: (Texture, bool),
    pub size: (u32, u32),
}

/// The view's target: its texture, bindless index, size and whether it has been written.
#[derive(Debug, Clone, Copy)]
struct Target {
    texture: Texture,
    index: u32,
    size: (u32, u32),
    written: bool,
}

/// The view's pipeline, parameters and target.
pub(crate) struct ViewPass {
    pipeline: Pipeline,
    params: Slot,
    target: Option<Target>,
}

impl ViewPass {
    pub(crate) fn new(
        device: &dyn Device,
        compiler: &dyn ShaderCompiler,
    ) -> Result<Self, RenderError> {
        Ok(Self {
            pipeline: compute_pipeline(device, compiler, "gi_view.slang", "gi_view")?,
            params: Slot::default(),
            target: None,
        })
    }

    /// The target for `screen` (half its size), made on first use or when the size changes.
    fn ensure_target(
        &mut self,
        device: &dyn Device,
        screen: &GiScreen,
    ) -> Result<Target, RenderError> {
        let size = (screen.size.0.div_ceil(2), screen.size.1.div_ceil(2));
        if let Some(t) = self.target.filter(|t| t.size == size) {
            return Ok(t);
        }
        if let Some(old) = self.target.take() {
            device.destroy_texture(old.texture);
        }
        let side = |v: u32| NonZeroU32::new(v).unwrap_or(NonZeroU32::MIN);
        let texture = device.create_texture(&TextureDesc {
            width: side(size.0),
            height: side(size.1),
            format: GATHER,
            usage: GATHER_USAGE,
            label: "photon view".into(),
            ..TextureDesc::default()
        })?;
        let target = Target {
            texture,
            index: device.texture_index(texture)?.0,
            size,
            written: false,
        };
        self.target = Some(target);
        Ok(target)
    }

    /// This frame's `view` of `scene` over `screen`; `cache` is the radiance cache's table (the
    /// `radiance_cache` view's input; none: that view is black).
    pub(crate) fn record(
        &mut self,
        device: &dyn Device,
        screen: &GiScreen,
        scene: &TraceScene,
        voxel: f32,
        view: GiView,
        cache: Option<u32>,
    ) -> Result<ViewWork, RenderError> {
        let mut target = self.ensure_target(device, screen)?;
        let rows = screen_rows(screen, voxel, target.size, [0; 3]);
        let bytes: Vec<u8> = rows
            .iter()
            .flatten()
            .flat_map(|w| w.to_le_bytes())
            .collect();
        self.params.write(device, &bytes, "photon view params")?;
        let mode = match view {
            GiView::SurfaceCache => 0,
            GiView::Cards => 1,
            GiView::DistanceFields => 2,
            GiView::RadianceCache => 3,
        };
        let push = [
            self.params.index(),
            target.index,
            mode,
            scene.clip[0],
            scene.clip[1],
            scene.cards,
            scene.instances,
            scene.instance_count,
            scene.normal,
            scene.radiance,
            cache.map_or(0, |t| t + 1),
            0,
        ];
        let pixels = target.size.0 * target.size.1;
        let commands = vec![
            Command::SetPipeline(self.pipeline),
            Command::PushConstants(push.iter().flat_map(|w| w.to_le_bytes()).collect()),
            Command::Dispatch {
                groups: concordia_rhi::dispatch_rows(pixels.div_ceil(GROUP)),
            },
        ];
        let work = ViewWork {
            commands,
            target: (target.texture, !target.written),
            size: target.size,
        };
        target.written = true;
        self.target = Some(target);
        Ok(work)
    }

    /// The bindless index of the view's target (what the forward pass shows).
    pub(crate) fn target_index(&self) -> Option<u32> {
        self.target.map(|t| t.index)
    }
}
