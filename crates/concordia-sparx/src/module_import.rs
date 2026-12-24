//! `VfxModuleImporter`: project modules under `assets/vfx/modules/`, a `<name>.vfxmod.ron`
//! descriptor beside its `<name>.slang` source (ADR-0240 item 1).
//!
//! Every problem is a [`VfxDiagnostic`] whose message starts `<file>:<line>: `.

use std::path::Path;

use crate::check::ProjectModules;

use concordia_assets::{
    Artifact, AssetDb, AssetError, AssetKind, AssetRef, ImportInput, ImportOutput, Importer, encode,
};
use serde::{Deserialize, Serialize};

use crate::contract::lint_module_source;
use crate::module::{ModuleDescriptor, module_signature, read_module};
use crate::validate::{VfxDiagnostic, line_of};

/// The descriptor's extension; the source is the same stem with `.slang`.
pub const MODULE_EXTENSION: &str = "vfxmod.ron";

/// An imported project module: its name (the function's), descriptor and Slang source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, concordia_reflect::Reflect)]
pub struct ProjectModule {
    /// The file stem, also the Slang function's name.
    pub name: String,
    /// The checked descriptor.
    pub descriptor: ModuleDescriptor,
    /// The linted source.
    pub source: String,
}

/// The module name a descriptor path gives (`cool` for `…/cool.vfxmod.ron`).
pub fn module_name(path: &Path) -> Option<&str> {
    path.file_name()?
        .to_str()?
        .strip_suffix(MODULE_EXTENSION)?
        .strip_suffix('.')
}

/// Reads a project module from its descriptor and source text, or every problem found.
pub fn read_project_module(
    path: &Path,
    descriptor_text: &str,
    source: &str,
) -> Result<ProjectModule, Vec<VfxDiagnostic>> {
    let file = slashed(path);
    let Some(name) = module_name(path) else {
        let message = format!("{file}:1: a module descriptor is named `<name>.{MODULE_EXTENSION}`");
        return Err(vec![VfxDiagnostic::schema("", message)]);
    };
    let source_file = slashed(&path.with_file_name(format!("{name}.slang")));
    let mut problems = Vec::new();
    if !is_identifier(name) {
        problems.push(VfxDiagnostic::schema(
            "",
            format!("{file}:1: `{name}` is not a Slang function name ([A-Za-z_][A-Za-z0-9_]*)"),
        ));
    }
    let descriptor = match read_module(descriptor_text) {
        Ok(descriptor) => Some(descriptor),
        Err(found) => {
            problems.extend(
                found
                    .into_iter()
                    .map(|d| located(&file, descriptor_text, d)),
            );
            None
        }
    };
    problems.extend(lint_module_source(&source_file, source));
    let signature = module_signature(name);
    if !source.contains(&signature) {
        problems.push(VfxDiagnostic::contract(
            "",
            format!("{source_file}:1: the source does not define `{signature}`"),
        ));
    }
    match descriptor {
        Some(descriptor) if problems.is_empty() => Ok(ProjectModule {
            name: name.to_owned(),
            descriptor,
            source: source.to_owned(),
        }),
        _ => Err(problems),
    }
}

/// The imported module an `asset:<id>` reference names: `None` when nothing is imported under it,
/// an error when the reference is malformed or names another kind of asset. Wrapped in a closure
/// (`|r| load_project_module(&mut db.borrow_mut(), r).map(|m| m.map(|m| m.descriptor))`), this
/// is the `asset:` module resolver effect validation takes.
pub fn load_project_module(
    db: &mut AssetDb,
    reference: &str,
) -> Result<Option<ProjectModule>, String> {
    let parsed: AssetRef = reference
        .parse()
        .map_err(|e: concordia_assets::AssetRefError| e.to_string())?;
    match db.load::<ProjectModule>(&parsed, AssetKind::VfxModule) {
        Ok(module) => Ok(Some(module)),
        Err(AssetError::NotFound(_)) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Project modules read from their files now (descriptor and `.slang`), found by `asset:<id>`
/// through the database's index: what `vfx.validate` and reloads check, so an edit counts
/// before it is imported.
#[derive(Debug, Clone, Copy)]
pub struct ModuleSources<'a> {
    /// The project root.
    pub root: &'a Path,
    /// The project's asset database (its id → path index).
    pub db: &'a AssetDb,
}

impl ProjectModules for ModuleSources<'_> {
    fn project_module(&self, reference: &str) -> Result<Option<(ProjectModule, String)>, String> {
        let Ok(AssetRef::Asset { id, .. }) = reference.parse::<AssetRef>() else {
            return Ok(None);
        };
        let Some(path) = self.db.path_of(id) else {
            return Ok(None);
        };
        let Some(name) = module_name(path) else {
            return Err(format!(
                "{reference} is {}, not a VFX module",
                slashed(path)
            ));
        };
        let source_path = path.with_file_name(format!("{name}.slang"));
        let read = |p: &Path| {
            std::fs::read_to_string(self.root.join(p)).map_err(|e| format!("{}: {e}", slashed(p)))
        };
        let module =
            read_project_module(path, &read(path)?, &read(&source_path)?).map_err(|problems| {
                let lines: Vec<_> = problems.iter().map(describe).collect();
                lines.join("; ")
            })?;
        Ok(Some((module, slashed(&source_path))))
    }
}

/// The importer for project modules.
#[derive(Debug, Clone, Copy, Default)]
pub struct VfxModuleImporter;

impl Importer for VfxModuleImporter {
    /// The module's name and source file come from its path.
    fn keys_on_identity(&self) -> bool {
        true
    }

    fn name(&self) -> &'static str {
        "vfx-module"
    }

    fn version(&self) -> u32 {
        1
    }
    fn output_types(&self) -> Vec<&'static concordia_reflect::TypeInfo> {
        vec![<ProjectModule as concordia_reflect::Reflect>::type_info()]
    }

    fn extensions(&self) -> &'static [&'static str] {
        &[MODULE_EXTENSION]
    }

    fn default_settings(&self) -> serde_json::Value {
        serde_json::Value::Object(serde_json::Map::new())
    }

    fn companions(&self, path: &Path, _bytes: &[u8]) -> Vec<String> {
        module_name(path)
            .map(|name| vec![format!("{name}.slang")])
            .unwrap_or_default()
    }

    fn import(&self, input: ImportInput<'_>) -> Result<ImportOutput, AssetError> {
        let fail = |reason: String| AssetError::Import {
            path: input.path.to_path_buf(),
            reason,
        };
        let text = std::str::from_utf8(input.bytes).map_err(|e| fail(e.to_string()))?;
        let companion = self.companions(input.path, input.bytes);
        let source_name = companion.first().ok_or_else(|| {
            fail(format!(
                "a module descriptor is named `<name>.{MODULE_EXTENSION}`"
            ))
        })?;
        let source_bytes = (input.read_relative)(source_name)
            .map_err(|e| fail(format!("the module source `{source_name}` is missing: {e}")))?;
        let source = String::from_utf8(source_bytes).map_err(|e| fail(e.to_string()))?;
        let module = read_project_module(input.path, text, &source).map_err(|problems| {
            let lines: Vec<_> = problems.iter().map(describe).collect();
            fail(lines.join("\n"))
        })?;
        let mut output = ImportOutput::default();
        output.artifacts.insert(
            String::new(),
            Artifact {
                kind: AssetKind::VfxModule,
                bytes: encode(&module)?,
            },
        );
        Ok(output)
    }
}

/// One diagnostic as a line of an import error.
fn describe(d: &VfxDiagnostic) -> String {
    match &d.suggestion {
        Some(fix) => format!("{} ({fix})", d.message),
        None => d.message.clone(),
    }
}

fn slashed(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

/// Whether `name` is a Slang identifier.
pub(crate) fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `d` with its message prefixed `<file>:<line>: `.
fn located(file: &str, text: &str, d: VfxDiagnostic) -> VfxDiagnostic {
    let line = line_of(text, &d);
    VfxDiagnostic {
        message: format!("{file}:{line}: {}", d.message),
        ..d
    }
}
