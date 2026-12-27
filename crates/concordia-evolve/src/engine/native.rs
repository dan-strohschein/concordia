//! 6.3's [`NativeHost`] behind the engine's seam: linked plugins load from the binary, others
//! from their approved library; a reload swaps in the approved new build.

use std::any::Any;
use std::sync::Arc;

use concordia_api::{ApiError, ApiErrorKind};
use concordia_assets::Importer;
use concordia_evolve_api::PluginDesc;
use concordia_gen_api::ContentProvider;
use concordia_reflect::TypeRegistry;
use concordia_script::{HostConfig, ScriptHost};
use concordia_terra::World;

use super::host::{LoadedPlugin, PluginHost, PluginSpec, ReloadCtx};
use crate::{ModuleKind, NativeHost, NativePlugin, PluginDir};

impl PluginHost for NativeHost {
    fn kind(&self) -> ModuleKind {
        ModuleKind::Native
    }

    fn load(
        &self,
        plugin: &PluginSpec<'_>,
        registry: &mut TypeRegistry,
    ) -> Result<Box<dyn LoadedPlugin>, ApiError> {
        let config = HostConfig::default();
        let loaded = if self.is_linked(plugin.id) {
            self.load_linked(plugin.id, registry, config)
        } else {
            PluginDir::open(plugin.dir)
                .and_then(|dir| NativeHost::load(self, &dir, plugin.lock, registry, config))
        };
        let loaded = loaded.map_err(|e| e.to_api_error())?;
        Ok(Box::new(loaded))
    }

    fn reload(
        &self,
        loaded: &mut dyn LoadedPlugin,
        plugin: &PluginSpec<'_>,
        ctx: ReloadCtx<'_>,
    ) -> Result<(), ApiError> {
        if self.is_linked(plugin.id) {
            return Err(ApiError::new(
                ApiErrorKind::NotPermitted,
                format!(
                    "plugin {} is linked into the binary; rebuild it to update",
                    plugin.id
                ),
            ));
        }
        let native = loaded
            .as_any_mut()
            .downcast_mut::<NativePlugin>()
            .ok_or_else(|| {
                ApiError::new(
                    ApiErrorKind::Internal,
                    format!("plugin {} was not loaded by the native host", plugin.id),
                )
            })?;
        let dir = PluginDir::open(plugin.dir).map_err(|e| e.to_api_error())?;
        let mut idle = World::new();
        let world = ctx.play.unwrap_or(&mut idle);
        NativeHost::reload(
            self,
            native,
            &dir,
            plugin.lock,
            ctx.registry,
            world,
            ctx.methods,
        )
        .map(drop)
        .map_err(|e| e.to_api_error())
    }
}

impl LoadedPlugin for NativePlugin {
    fn desc(&self) -> &PluginDesc {
        NativePlugin::desc(self)
    }

    fn register_methods(
        &self,
        methods: &concordia_api::MethodRegistry,
    ) -> Result<Vec<String>, ApiError> {
        NativePlugin::register_methods(self, methods)
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn script_host(&self) -> Option<&ScriptHost> {
        Some(self.host())
    }

    fn importers(&self) -> &[Arc<dyn Importer>] {
        NativePlugin::importers(self)
    }

    fn providers(&self) -> &[Arc<dyn ContentProvider>] {
        NativePlugin::providers(self)
    }
}
