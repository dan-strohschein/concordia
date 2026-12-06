//! The descriptors a plugin hands the engine: [`PluginDesc`] and its parts.

use concordia_reflect::{Reflect, TypeDesc, schema_for};
use concordia_script_protocol::{ModuleDesc, ProcessorDesc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::names;
use crate::{EVOLVE_API_VERSION, PluginId, RegisterError};

/// An Engine API method a plugin serves, named `<id-last-segment>.<verb>` (decision D5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MethodDesc {
    /// The verb after the plugin's prefix.
    pub verb: String,
    /// True if it changes engine or project state (it then needs an actor).
    pub mutates: bool,
    /// The agent-facing description (the MCP tool description).
    pub description: String,
    /// JSON Schema of the params (an object).
    pub params_schema: Value,
    /// JSON Schema of the result (an object).
    pub result_schema: Value,
}

impl MethodDesc {
    /// A read-only method taking `{}` and returning an object.
    pub fn new(verb: &str, description: &str) -> Self {
        Self {
            verb: verb.to_owned(),
            mutates: false,
            description: description.to_owned(),
            params_schema: json!({"type": "object", "properties": {}, "additionalProperties": false}),
            result_schema: json!({"type": "object"}),
        }
    }

    /// Marks the method as mutating.
    #[must_use]
    pub fn mutating(mut self) -> Self {
        self.mutates = true;
        self
    }

    /// Params schema generated from `P`'s reflection (never hand-written).
    #[must_use]
    pub fn params<P: Reflect>(mut self) -> Self {
        self.params_schema = schema_for(P::type_info());
        self
    }

    /// Result schema generated from `R`'s reflection.
    #[must_use]
    pub fn result<R: Reflect>(mut self) -> Self {
        self.result_schema = schema_for(R::type_info());
        self
    }
}

/// A registered method: its full name and descriptor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MethodDecl {
    /// Wire name, `<id-last-segment>.<verb>`.
    pub name: String,
    /// The descriptor.
    #[serde(flatten)]
    pub desc: MethodDesc,
}

/// An asset importer (wraps `concordia-assets`' `Importer` in the host).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImporterDesc {
    /// Unique importer name (written to sidecars).
    pub name: String,
    /// Bumped when output changes.
    pub version: u32,
    /// Lowercase extensions handled, without the dot.
    pub extensions: Vec<String>,
}

/// A gen content provider (wraps `concordia-gen`'s `ContentProvider` in the host).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GenDesc {
    /// Provider id.
    pub id: String,
    /// What it makes (a `GenKind` name, e.g. `mesh`).
    pub kind: String,
    /// File extensions it writes, without dots.
    pub extensions: Vec<String>,
    /// JSON Schema of its request.
    pub request_schema: Value,
    /// Whether it runs in-process from code.
    pub procedural: bool,
    /// Its output version, bumped when output changes (`None`: the plugin's semver major).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
}

/// A Studio role or skill file a plugin ships (synced as `plugin-<id>-<name>`, ADR-0073).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudioFile {
    /// File name stem.
    pub name: String,
    /// File contents.
    pub contents: String,
}

/// Everything a plugin registers: the script [`ModuleDesc`] (types, components, processors)
/// plus the Evolve extension points. Its JSON form crosses the native ABI and the WIT world;
/// lists a later minor API adds default to empty, so older descriptors still parse.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginDesc {
    /// The plugin id.
    pub id: PluginId,
    /// The Evolve API version the plugin was built against.
    pub evolve_api: semver::Version,
    /// Types, components and processors, in the script protocol's shape.
    pub module: ModuleDesc,
    /// Resource types.
    #[serde(default)]
    pub resources: Vec<TypeDesc>,
    /// Engine API methods.
    #[serde(default)]
    pub methods: Vec<MethodDecl>,
    /// Asset importers.
    #[serde(default)]
    pub importers: Vec<ImporterDesc>,
    /// Gen content providers.
    #[serde(default)]
    pub gen_providers: Vec<GenDesc>,
    /// Studio roles.
    #[serde(default)]
    pub studio_roles: Vec<StudioFile>,
    /// Studio skills.
    #[serde(default)]
    pub studio_skills: Vec<StudioFile>,
}

impl PluginDesc {
    /// An empty descriptor for `id`, built against this crate's [`EVOLVE_API_VERSION`].
    pub fn new(id: PluginId) -> Self {
        let module = ModuleDesc {
            name: id.as_str().to_owned(),
            ..ModuleDesc::default()
        };
        Self {
            id,
            evolve_api: EVOLVE_API_VERSION,
            module,
            resources: Vec::new(),
            methods: Vec::new(),
            importers: Vec::new(),
            gen_providers: Vec::new(),
            studio_roles: Vec::new(),
            studio_skills: Vec::new(),
        }
    }

    /// The descriptor as JSON (the form that crosses the native ABI and WIT).
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Parses and re-validates a descriptor from JSON.
    pub fn from_json(text: &str) -> Result<Self, RegisterError> {
        let desc: Self = serde_json::from_str(text).map_err(|e| RegisterError::Invalid {
            what: "plugin descriptor",
            name: String::new(),
            reason: e.to_string(),
        })?;
        desc.validate()?;
        Ok(desc)
    }

    /// Checks every item as the [`crate::Registrar`] did, so a descriptor from a guest is trusted
    /// no more than one built here.
    pub fn validate(&self) -> Result<(), RegisterError> {
        let mut fresh = Self::new(self.id.clone());
        fresh.module.version = self.module.version;
        for ty in &self.module.types {
            fresh.check_type("type", ty)?;
            fresh.module.types.push(ty.clone());
        }
        for ty in &self.module.components {
            fresh.add_component(ty.clone())?;
        }
        for ty in &self.module.signals {
            fresh.check_type("signal", ty)?;
            fresh.module.signals.push(ty.clone());
        }
        for ty in &self.resources {
            fresh.add_resource(ty.clone())?;
        }
        for p in &self.module.processors {
            fresh.add_system(p.clone())?;
        }
        for m in &self.methods {
            if m.name != fresh.method_name(&m.desc.verb) {
                return Err(RegisterError::Invalid {
                    what: "method",
                    name: m.name.clone(),
                    reason: format!("its name must be {}", fresh.method_name(&m.desc.verb)),
                });
            }
            fresh.add_method(m.desc.clone())?;
        }
        self.importers
            .iter()
            .try_for_each(|i| fresh.add_importer(i.clone()))?;
        self.gen_providers
            .iter()
            .try_for_each(|g| fresh.add_gen(g.clone()))?;
        self.studio_roles
            .iter()
            .try_for_each(|f| fresh.add_studio("studio role", f.clone()))?;
        self.studio_skills
            .iter()
            .try_for_each(|f| fresh.add_studio("studio skill", f.clone()))?;
        fresh.module.traits.clone_from(&self.module.traits);
        fresh.module.validate()?;
        Ok(())
    }

    /// A method's wire name: `<id-last-segment>.<verb>`.
    pub fn method_name(&self, verb: &str) -> String {
        format!("{}.{verb}", self.id.last_segment())
    }

    pub(crate) fn add_component(&mut self, ty: TypeDesc) -> Result<(), RegisterError> {
        self.check_type("component", &ty)?;
        self.module.components.push(ty);
        Ok(())
    }

    pub(crate) fn add_resource(&mut self, ty: TypeDesc) -> Result<(), RegisterError> {
        self.check_type("resource", &ty)?;
        self.resources.push(ty);
        Ok(())
    }

    pub(crate) fn add_system(&mut self, p: ProcessorDesc) -> Result<(), RegisterError> {
        names::namespaced("system", &p.name, self.id.as_str())?;
        for other in p.after.iter().chain(&p.before) {
            names::ordering(&p.name, other)?;
        }
        if self.module.processors.iter().any(|q| q.name == p.name) {
            return Err(duplicate("system", &p.name));
        }
        self.module.processors.push(p);
        Ok(())
    }

    pub(crate) fn add_method(&mut self, desc: MethodDesc) -> Result<String, RegisterError> {
        names::verb(&desc.verb)?;
        let name = self.method_name(&desc.verb);
        names::non_empty("method", &name, "description", &desc.description)?;
        names::object_schema("method", &name, "params_schema", &desc.params_schema)?;
        names::object_schema("method", &name, "result_schema", &desc.result_schema)?;
        if self.methods.iter().any(|m| m.name == name) {
            return Err(duplicate("method", &name));
        }
        self.methods.push(MethodDecl {
            name: name.clone(),
            desc,
        });
        Ok(name)
    }

    pub(crate) fn add_importer(&mut self, desc: ImporterDesc) -> Result<(), RegisterError> {
        names::slug("importer", &desc.name)?;
        names::extensions("importer", &desc.name, &desc.extensions)?;
        if self.importers.iter().any(|i| i.name == desc.name) {
            return Err(duplicate("importer", &desc.name));
        }
        self.importers.push(desc);
        Ok(())
    }

    pub(crate) fn add_gen(&mut self, desc: GenDesc) -> Result<(), RegisterError> {
        names::slug("gen provider", &desc.id)?;
        names::slug("gen provider", &desc.kind).map_err(|_| RegisterError::Invalid {
            what: "gen provider",
            name: desc.id.clone(),
            reason: format!("kind {:?} must be a lowercase GenKind name", desc.kind),
        })?;
        names::extensions("gen provider", &desc.id, &desc.extensions)?;
        names::object_schema(
            "gen provider",
            &desc.id,
            "request_schema",
            &desc.request_schema,
        )?;
        if self.gen_providers.iter().any(|g| g.id == desc.id) {
            return Err(duplicate("gen provider", &desc.id));
        }
        self.gen_providers.push(desc);
        Ok(())
    }

    pub(crate) fn add_studio(
        &mut self,
        what: &'static str,
        file: StudioFile,
    ) -> Result<(), RegisterError> {
        names::slug(what, &file.name)?;
        names::non_empty(what, &file.name, "contents", &file.contents)?;
        let list = match what {
            "studio role" => &mut self.studio_roles,
            _ => &mut self.studio_skills,
        };
        if list.iter().any(|f| f.name == file.name) {
            return Err(duplicate(what, &file.name));
        }
        list.push(file);
        Ok(())
    }

    fn check_type(&self, what: &'static str, ty: &TypeDesc) -> Result<(), RegisterError> {
        names::namespaced(what, &ty.name, self.id.as_str())?;
        let taken = self
            .module
            .types
            .iter()
            .chain(&self.module.components)
            .chain(&self.module.signals)
            .chain(&self.resources)
            .any(|t| t.name == ty.name);
        if taken {
            return Err(duplicate(what, &ty.name));
        }
        Ok(())
    }
}

fn duplicate(what: &'static str, name: &str) -> RegisterError {
    RegisterError::Duplicate {
        what,
        name: name.to_owned(),
    }
}
