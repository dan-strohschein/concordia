//! GI's scene on hardware ray tracing (M4 4.8c): its proxies' acceleration structures, built by
//! `concordia_bvh::hardware` (shared with the path tracer).

use concordia_bvh::hardware::HardwareAccel;
use concordia_rhi::Device;

use super::GiScene;
use crate::RenderError;

/// GI's scene as acceleration structures (instance ids = their indices in the scene).
#[derive(Debug, Default)]
pub(crate) struct HardwareScene(HardwareAccel);

impl HardwareScene {
    /// Rebuilds what changed and returns the top level's bindless index.
    pub(crate) fn sync(
        &mut self,
        device: &dyn Device,
        scene: &GiScene,
    ) -> Result<u32, RenderError> {
        Ok(self.0.sync(device, scene.accel(), scene.mesh_version())?)
    }
}
