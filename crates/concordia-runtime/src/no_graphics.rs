//! [`crate::graphics`] in a build without the `render` feature: a server knows what a scene's render
//! components are and leaves them alone.

use std::sync::Arc;

use concordia_anim::AnimModule;
use concordia_api::EngineModule;
use concordia_audio::Backend;
use concordia_cloth::{ClothModule, ClothSettings};
use concordia_input::InputModule;
use concordia_reflect::{RegistryError, TypeRegistry};
use concordia_rig::engine::RigModule;
use concordia_sparx::engine::VfxModule;
use concordia_ui::UiModule;

use crate::error::AppError;
use crate::manifest::Manifest;
use crate::project::ProjectWith;
use crate::tools::ProjectTools;

/// There is no sound output.
pub(crate) fn audio_device() -> Backend {
    Backend::None
}

/// Nothing: every module stays as it is.
pub(crate) struct Graphics;

impl Graphics {
    pub(crate) fn new(_: &Manifest) -> Self {
        Self
    }

    pub(crate) fn input(&self, input: InputModule) -> InputModule {
        input
    }

    pub(crate) fn ui(&self, ui: UiModule) -> UiModule {
        ui
    }

    pub(crate) fn vfx<T: ProjectTools>(
        &self,
        _: &ProjectWith<T>,
        module: VfxModule,
    ) -> Result<VfxModule, AppError> {
        Ok(module)
    }

    /// Garments aren't solved: cloth is presentation only.
    pub(crate) fn cloth<T: ProjectTools>(
        &self,
        _: &ProjectWith<T>,
        settings: ClothSettings,
    ) -> Result<ClothModule, AppError> {
        Ok(ClothModule::on_cpu(ClothSettings {
            simulate: false,
            ..settings
        }))
    }

    pub(crate) fn render<T: ProjectTools>(
        &self,
        _: &ProjectWith<T>,
        _: Option<&Arc<AnimModule>>,
        _: Option<&Arc<RigModule>>,
        modules: &mut Vec<Arc<dyn EngineModule>>,
    ) -> Result<(), AppError> {
        modules.push(Arc::new(RenderTypes));
        Ok(())
    }
}

/// The render components' types, so scenes and scripts that name them load.
#[derive(Debug)]
struct RenderTypes;

impl EngineModule for RenderTypes {
    fn name(&self) -> &'static str {
        "render"
    }

    fn register_types(&self, registry: &mut TypeRegistry) -> Result<(), RegistryError> {
        concordia_render_types::register_types(registry)
    }
}
