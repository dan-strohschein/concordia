//! `VfxModuleImporter`: project modules under `assets/vfx/modules/`, a `<name>.vfxmod.ron`
//! descriptor beside its `<name>.slang` source (ADR-0240 item 1).
//!
//! Every problem is a [`VfxDiagnostic`] whose message starts `<file>:<line>: `.

use std::path::Path;

use concordia_assets::{
    Artifact, AssetDb, AssetError, AssetKind, AssetRef, ImportInput, ImportOutput, Importer, encode,
};
use serde::{Deserialize, Serialize};

use crate::contract::lint_module_source;
use crate::module::{ModuleDescriptor, module_signature, read_module};
use crate::validate::VfxDiagnostic;

/// The descriptor's extension; the source is the same stem with `.slang`.
pub const MODULE_EXTENSION: &str = "vfxmod.ron";

/// An imported project module: its name (the function's), descriptor and Slang source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    let parsed: AssetRef = reference.parse().map_err(|e: AssetError| e.to_string())?;
    match db.load::<ProjectModule>(&parsed, AssetKind::VfxModule) {
        Ok(module) => Ok(Some(module)),
        Err(AssetError::NotFound(_)) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// The importer for project modules.
#[derive(Debug, Clone, Copy, Default)]
pub struct VfxModuleImporter;

impl Importer for VfxModuleImporter {
    fn name(&self) -> &'static str {
        "vfx-module"
    }

    fn version(&self) -> u32 {
        1
    }

    fn extensions(&self) -> &'static [&'static str] {
        &[MODULE_EXTENSION]
    }

    fn default_settings(&self) -> serde_json::Value {
        serde_json::Value::Object(serde_json::Map::new())
    }

    fn companions(&self, path: &Path) -> Vec<String> {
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
        let companion = self.companions(input.path);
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

/// The 1-based line a diagnostic points at: a syntax error's own line, else its JSON Pointer
/// followed through the text's keys.
fn line_of(text: &str, d: &VfxDiagnostic) -> usize {
    let syntax = d
        .message
        .strip_prefix("line ")
        .and_then(|rest| rest.split(',').next())
        .and_then(|n| n.parse().ok());
    syntax.unwrap_or_else(|| pointer_line(text, &d.path))
}

/// Finds each key of `pointer` in turn, each at or after the line of the one before.
fn pointer_line(text: &str, pointer: &str) -> usize {
    let lines: Vec<&str> = text.lines().collect();
    let mut at = 0;
    for token in pointer.split('/').skip(1) {
        let token = token.replace("~1", "/").replace("~0", "~");
        if token.parse::<usize>().is_ok() {
            continue;
        }
        let quoted = format!("\"{token}\"");
        let field = format!("{token}:");
        let found = lines[at..].iter().position(|line| {
            let line = line.trim_start();
            line.starts_with(&quoted) || line.starts_with(&field)
        });
        match found {
            Some(offset) => at += offset,
            None => break,
        }
    }
    at + 1
}
