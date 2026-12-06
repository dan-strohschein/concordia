//! The [`Registrar`]: builds a [`PluginDesc`] and keeps the method dispatch table.

use std::collections::BTreeMap;

use concordia_reflect::TypeDesc;
use concordia_script_protocol::ProcessorDesc;
use serde_json::Value;

use crate::{
    GenDesc, HostApi, ImporterDesc, MethodDesc, MethodHandler, Plugin, PluginDesc, PluginError,
    PluginId, RegisterError, StudioFile,
};

/// Collects what one plugin registers, checking every name as it arrives.
pub struct Registrar {
    desc: PluginDesc,
    handlers: BTreeMap<String, MethodHandler>,
}

impl std::fmt::Debug for Registrar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Registrar")
            .field("desc", &self.desc)
            .field("handlers", &self.handlers.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl Registrar {
    /// An empty registrar for plugin `id`.
    pub fn new(id: PluginId) -> Self {
        Self {
            desc: PluginDesc::new(id),
            handlers: BTreeMap::new(),
        }
    }

    /// Runs `plugin`'s registration for `id` and checks the result as a script module.
    pub fn load(id: PluginId, plugin: &dyn Plugin) -> Result<Self, RegisterError> {
        let mut registrar = Self::new(id);
        plugin.register(&mut registrar)?;
        registrar.desc.module.validate()?;
        Ok(registrar)
    }

    /// The plugin id.
    pub fn id(&self) -> &PluginId {
        &self.desc.id
    }

    /// What has been registered so far.
    pub fn desc(&self) -> &PluginDesc {
        &self.desc
    }

    /// A component type, named `<plugin-id>.<Type>`.
    pub fn component(&mut self, ty: TypeDesc) -> Result<(), RegisterError> {
        self.desc.add_component(ty)
    }

    /// A resource type, named `<plugin-id>.<Type>`.
    pub fn resource(&mut self, ty: TypeDesc) -> Result<(), RegisterError> {
        self.desc.add_resource(ty)
    }

    /// A system: a processor named `<plugin-id>.<name>` in a `Phase`, ordered by namespaced
    /// `after`/`before` names.
    pub fn system(&mut self, processor: ProcessorDesc) -> Result<(), RegisterError> {
        self.desc.add_system(processor)
    }

    /// An Engine API method `<id-last-segment>.<verb>` and its handler.
    pub fn method(
        &mut self,
        desc: MethodDesc,
        handler: impl Fn(&Value, &mut dyn HostApi) -> Result<Value, PluginError> + Send + Sync + 'static,
    ) -> Result<(), RegisterError> {
        let name = self.desc.add_method(desc)?;
        self.handlers.insert(name, Box::new(handler));
        Ok(())
    }

    /// An asset importer.
    pub fn importer(&mut self, desc: ImporterDesc) -> Result<(), RegisterError> {
        self.desc.add_importer(desc)
    }

    /// A gen content provider.
    pub fn gen_provider(&mut self, desc: GenDesc) -> Result<(), RegisterError> {
        self.desc.add_gen(desc)
    }

    /// A Studio role file (enabled only by an admin in `team.toml`, decision D5).
    pub fn studio_role(&mut self, name: &str, contents: &str) -> Result<(), RegisterError> {
        self.desc
            .add_studio("studio role", studio_file(name, contents))
    }

    /// A Studio skill file.
    pub fn studio_skill(&mut self, name: &str, contents: &str) -> Result<(), RegisterError> {
        self.desc
            .add_studio("studio skill", studio_file(name, contents))
    }

    /// Reserved (decision D1): editor panels wait for M18's shell; always refused.
    pub fn editor_panel(&mut self, name: &str) -> Result<(), RegisterError> {
        let _ = name;
        Err(RegisterError::Reserved {
            point: "editor_panel",
        })
    }

    /// Reserved (decision D1): the render graph has no outside hook yet; always refused.
    pub fn render_pass(&mut self, name: &str) -> Result<(), RegisterError> {
        let _ = name;
        Err(RegisterError::Reserved {
            point: "render_pass",
        })
    }

    /// Calls the plugin's method `method` with `params` (an object).
    pub fn call(
        &self,
        method: &str,
        params: &Value,
        host: &mut dyn HostApi,
    ) -> Result<Value, PluginError> {
        let handler = self
            .handlers
            .get(method)
            .ok_or_else(|| PluginError::MethodNotFound {
                plugin: self.desc.id.to_string(),
                method: method.to_owned(),
            })?;
        if !params.is_object() {
            return Err(PluginError::InvalidParams(format!(
                "{method} takes a JSON object"
            )));
        }
        handler(params, host)
    }
}

fn studio_file(name: &str, contents: &str) -> StudioFile {
    StudioFile {
        name: name.to_owned(),
        contents: contents.to_owned(),
    }
}
