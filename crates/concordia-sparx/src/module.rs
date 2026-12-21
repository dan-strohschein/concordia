//! Module descriptors: the contents of a `.vfxmod.ron` file (ADR-0240), and the built-in library.

use std::collections::BTreeMap;

use concordia_reflect::{Reflect, validate_json_all};
use serde::{Deserialize, Serialize};

use crate::format::{AttrType, Value};
use crate::validate::{VfxDiagnostic, check_name, from_reflect, from_scene, pointer};

/// The prefix of a built-in module reference.
pub const BUILTIN_PREFIX: &str = "builtin:vfx-module/";

/// A stage a module may run in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Reflect)]
pub enum Stage {
    /// Once per particle, when it spawns.
    Spawn,
    /// Every frame, for every live particle.
    Update,
}

impl Stage {
    /// The stack this stage runs (`spawn_stack` or `update_stack`).
    pub fn stack(self) -> &'static str {
        match self {
            Self::Spawn => "spawn_stack",
            Self::Update => "update_stack",
        }
    }
}

/// An inclusive bound on a parameter's value (every component, for vectors).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ParamRange {
    /// The lowest value.
    pub min: f32,
    /// The highest value.
    pub max: f32,
}

/// One parameter of a module: its type, default, range and doc.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ModuleParam {
    /// Its type.
    pub ty: AttrType,
    /// The value used when an effect gives no argument (of type `ty`).
    pub default: Value,
    /// The allowed values (none: any finite value).
    #[serde(default)]
    pub range: Option<ParamRange>,
    /// One line for agents and authors.
    pub doc: String,
}

/// A module's descriptor: where it may run, what it reads and writes, and its parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ModuleDescriptor {
    /// The stages it may run in.
    pub stages: Vec<Stage>,
    /// Attributes it reads, with their types.
    #[serde(default)]
    pub reads: BTreeMap<String, AttrType>,
    /// Attributes it writes, with their types.
    #[serde(default)]
    pub writes: BTreeMap<String, AttrType>,
    /// Attributes among `reads` it reads as zero when no module writes them (M21 21.47).
    #[serde(default)]
    pub zeroed: Vec<String>,
    /// Parameters by name.
    #[serde(default)]
    pub params: BTreeMap<String, ModuleParam>,
    /// Data interfaces it needs, by name.
    #[serde(default)]
    pub interfaces: Vec<String>,
    /// What it does, in one line.
    pub doc: String,
}

/// Reads `.vfxmod.ron` text into a valid descriptor, or every problem found.
pub fn read_module(text: &str) -> Result<ModuleDescriptor, Vec<VfxDiagnostic>> {
    let json = concordia_scene::document_json::<ModuleDescriptor>(text)
        .map_err(|e| vec![from_scene(&e)])?;
    let shape: Vec<_> = validate_json_all(&json, ModuleDescriptor::type_info())
        .iter()
        .map(from_reflect)
        .collect();
    if !shape.is_empty() {
        return Err(shape);
    }
    let module: ModuleDescriptor = serde_json::from_value(json)
        .map_err(|e| vec![VfxDiagnostic::schema("", format!("ModuleDescriptor: {e}"))])?;
    match validate_module(&module) {
        problems if problems.is_empty() => Ok(module),
        problems => Err(problems),
    }
}

/// Writes `module` as canonical `.vfxmod.ron` text (ADR-0009).
pub fn write_module(module: &ModuleDescriptor) -> Result<String, concordia_scene::SceneError> {
    concordia_scene::write_document(module)
}

/// Every structural problem in `module` (empty when it is valid).
pub fn validate_module(module: &ModuleDescriptor) -> Vec<VfxDiagnostic> {
    let mut out = Vec::new();
    if module.stages.is_empty() {
        out.push(VfxDiagnostic::schema(
            "/stages",
            "a module runs in at least one stage",
        ));
    }
    if module.doc.trim().is_empty() {
        out.push(VfxDiagnostic::schema(
            "/doc",
            "a module needs a one-line doc",
        ));
    }
    for (field, attrs) in [("reads", &module.reads), ("writes", &module.writes)] {
        for name in attrs.keys() {
            check_name(name, &pointer(&[field, name]), &mut out);
        }
    }
    for name in module
        .zeroed
        .iter()
        .filter(|n| !module.reads.contains_key(*n))
    {
        out.push(VfxDiagnostic::schema(
            "/zeroed",
            format!("`{name}` is zeroed but not read; list it under `reads`"),
        ));
    }
    for name in &module.interfaces {
        check_name(name, "/interfaces", &mut out);
    }
    for (name, param) in &module.params {
        let at = pointer(&["params", name]);
        check_name(name, &at, &mut out);
        check_param(param, &at, &mut out);
    }
    out
}

fn check_param(param: &ModuleParam, at: &str, out: &mut Vec<VfxDiagnostic>) {
    if param.default.ty() != param.ty {
        out.push(VfxDiagnostic::schema(
            format!("{at}/default"),
            format!(
                "the default is {:?}, the parameter is {:?}",
                param.default.ty(),
                param.ty
            ),
        ));
    }
    if param.doc.trim().is_empty() {
        out.push(VfxDiagnostic::schema(
            format!("{at}/doc"),
            "every parameter needs a one-line doc",
        ));
    }
    if let Some(range) = param.range
        && !(range.min.is_finite() && range.max.is_finite() && range.min <= range.max)
    {
        out.push(VfxDiagnostic::schema(
            format!("{at}/range"),
            "a range needs finite bounds with min ≤ max",
        ));
    }
}

/// A built-in module: its name, descriptor text and Slang source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuiltinModule {
    /// Its name (`builtin:vfx-module/<name>`), also its function's name.
    pub name: &'static str,
    /// The `.vfxmod.ron` text.
    pub descriptor: &'static str,
    /// The `.slang` source (one function).
    pub source: &'static str,
}

impl BuiltinModule {
    /// Its reference, `builtin:vfx-module/<name>`.
    pub fn reference(&self) -> String {
        format!("{BUILTIN_PREFIX}{}", self.name)
    }

    /// Its source path relative to the crate (`modules/<name>.slang`).
    pub fn source_path(&self) -> String {
        format!("modules/{}.slang", self.name)
    }
}

macro_rules! builtins {
    ($($name:literal),* $(,)?) => {
        &[$(BuiltinModule {
            name: $name,
            descriptor: include_str!(concat!("../modules/", $name, ".vfxmod.ron")),
            source: include_str!(concat!("../modules/", $name, ".slang")),
        }),*]
    };
}

/// Every built-in module, by name.
pub const BUILTIN_MODULES: &[BuiltinModule] = builtins![
    "collide_depth",
    "collide_plane",
    "collide_sdf",
    "color_over_life",
    "curl_noise_force",
    "drag",
    "dynamic_parameter",
    "flipbook_frame",
    "follow_emitter",
    "gravity",
    "inherit_motion",
    "inherit_velocity",
    "init_color",
    "init_frame",
    "init_lifetime",
    "init_rotation",
    "init_size",
    "init_velocity_box",
    "init_velocity_cone",
    "init_velocity_from_point",
    "keep_velocity",
    "kill_by_age",
    "kill_in_box",
    "limit_speed",
    "orbit",
    "point_attractor",
    "radial_velocity",
    "rotate",
    "scale_color",
    "scale_size",
    "scale_velocity",
    "size_over_life",
    "spawn_box",
    "spawn_cone",
    "spawn_point",
    "spawn_ring",
    "spawn_sphere",
    "spawn_torus",
    "vortex_force",
];

/// The built-in module a reference names (`builtin:vfx-module/<name>`), if any.
pub fn builtin_module(reference: &str) -> Option<&'static BuiltinModule> {
    let name = reference.strip_prefix(BUILTIN_PREFIX)?;
    BUILTIN_MODULES.iter().find(|m| m.name == name)
}

/// The generated signature a module's source defines:
/// `void <name>(in <Name>Reads r, inout <Name>Writes w, <Name>Params p, SparxCtx ctx)`.
pub fn module_signature(name: &str) -> String {
    let n = pascal_case(name);
    format!("void {name}(in {n}Reads r, inout {n}Writes w, {n}Params p, SparxCtx ctx)")
}

/// `spawn_sphere` as `SpawnSphere`: the prefix of a module's generated struct names.
pub fn pascal_case(name: &str) -> String {
    name.split('_')
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map_or(String::new(), |first| {
                first.to_ascii_uppercase().to_string() + chars.as_str()
            })
        })
        .collect()
}
