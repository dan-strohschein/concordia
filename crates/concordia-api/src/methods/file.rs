//! `file.read` and `file.write` (ADR-0384): the editor's code tabs read and save a project's text
//! files. Editor-only: agents edit files with their own tools.

use std::path::{Component, Path};

use concordia_command::Actor;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::engine::Engine;
use crate::error::{ApiError, ApiErrorKind};
use crate::method::{Audience, CallCtx, Method, MethodInfo};

/// The text files a code tab may open, by extension (the editor's language table matches it).
pub const TEXT_EXTENSIONS: [&str; 22] = [
    "rs", "ron", "toml", "slang", "wit", "md", "json", "yaml", "yml", "txt", "c", "h", "cc", "cpp",
    "hpp", "zig", "ts", "go", "swift", "js", "wat", "lock",
];

/// The largest file a code tab opens.
pub const MAX_TEXT_BYTES: u64 = 2 * 1024 * 1024;

/// Folders a code tab never reads or writes: engine state, version control and build output.
const SKIPPED_DIRS: [&str; 2] = ["target", "node_modules"];

/// Read a project text file for a code tab.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct FileRead;

/// `file.read` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct FileReadParams {
    /// Project-relative path, e.g. `scripts/wanderers/src/lib.rs`.
    pub path: String,
}

/// `file.read` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct FileReadResult {
    /// The file's text.
    pub text: String,
    /// The text's version: pass it back to `file.write`.
    pub version: String,
}

/// Save a project text file from a code tab, unless it changed on disk since it was read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct FileWrite;

/// `file.write` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct FileWriteParams {
    /// Project-relative path, e.g. `scripts/wanderers/src/lib.rs`.
    pub path: String,
    /// The new text.
    pub text: String,
    /// The version `file.read` (or the last write) returned; `None` for a new file.
    pub version: Option<String>,
    /// Overwrite even when the file changed on disk since `version`.
    pub force: Option<bool>,
    /// Actor (defaults to the session's).
    pub actor: Option<Actor>,
}

/// `file.write` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct FileWriteResult {
    /// The text was written; `false` when the file changed on disk since `version` (nothing written).
    pub saved: bool,
    /// The version now on disk (the new text's when saved, else the changed file's).
    pub version: String,
}

impl Method for FileRead {
    const NAME: &'static str = "file.read";
    const MUTATES: bool = false;
    const AUDIENCE: Audience = Audience::editor;
    type Params = FileReadParams;
    type Result = FileReadResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: FileReadParams,
    ) -> Result<FileReadResult, ApiError> {
        let extension = text_extension(&p.path)?;
        check_size(engine, &p.path)?;
        let text = engine
            .read_text(&p.path, extension)?
            .ok_or_else(|| io(format!("{}: no such file", p.path)))?;
        Ok(FileReadResult {
            version: version_of(&text),
            text,
        })
    }
}

impl Method for FileWrite {
    const NAME: &'static str = "file.write";
    const MUTATES: bool = true;
    const AUDIENCE: Audience = Audience::editor;
    type Params = FileWriteParams;
    type Result = FileWriteResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: FileWriteParams,
    ) -> Result<FileWriteResult, ApiError> {
        let extension = text_extension(&p.path)?;
        if p.text.len() as u64 > MAX_TEXT_BYTES {
            return Err(too_big(&p.path).at("/text"));
        }
        let on_disk = engine.read_text(&p.path, extension)?;
        let disk_version = on_disk.as_deref().map(version_of);
        if p.force != Some(true) && disk_version != p.version {
            return Ok(FileWriteResult {
                saved: false,
                version: disk_version.unwrap_or_default(),
            });
        }
        let label = format!("Save {}", p.path);
        match engine.scene.is_some() {
            // An open scene records the save as one undoable edit by the caller.
            true => {
                engine.write_text(ctx, &label, &p.path, extension, &p.text)?;
            }
            false => write_plain(engine, &p.path, extension, &p.text)?,
        }
        Ok(FileWriteResult {
            saved: true,
            version: version_of(&p.text),
        })
    }
}

/// The text's version: a stable 64-bit FNV-1a hash of its bytes, in hex.
pub fn version_of(text: &str) -> String {
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    format!("{hash:016x}")
}

/// The path's extension when it names a text file a code tab may open, inside the project.
fn text_extension(path: &str) -> Result<&str, ApiError> {
    let relative = Path::new(path);
    let mut parts = relative.components().peekable();
    while let Some(part) = parts.next() {
        let Component::Normal(name) = part else {
            return Err(invalid(
                path,
                "must be project-relative, without .. or a leading /",
            ));
        };
        let name = name.to_string_lossy();
        let folder = parts.peek().is_some();
        if name.starts_with('.') || (folder && SKIPPED_DIRS.contains(&name.as_ref())) {
            return Err(invalid(path, "is in a hidden or build folder"));
        }
    }
    relative
        .extension()
        .and_then(|e| e.to_str())
        .and_then(|e| TEXT_EXTENSIONS.iter().copied().find(|t| *t == e))
        .ok_or_else(|| invalid(path, "is not a text file a code tab can open"))
}

fn check_size(engine: &Engine, path: &str) -> Result<(), ApiError> {
    match std::fs::metadata(engine.project().join(path)) {
        Ok(meta) if meta.len() > MAX_TEXT_BYTES => Err(too_big(path)),
        _ => Ok(()),
    }
}

/// Without an open scene there is no command log to undo in: the save goes straight to disk.
fn write_plain(engine: &Engine, path: &str, extension: &str, text: &str) -> Result<(), ApiError> {
    let file = engine.project_file(path, extension)?;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| io(format!("{path}: {e}")))?;
    }
    let partial = file.with_extension(format!("{extension}.saving"));
    std::fs::write(&partial, text)
        .and_then(|()| std::fs::rename(&partial, &file))
        .map_err(|e| io(format!("{path}: {e}")))
}

fn invalid(path: &str, why: &str) -> ApiError {
    ApiError::new(ApiErrorKind::InvalidParams, format!("{path:?} {why}")).at("/path")
}

fn too_big(path: &str) -> ApiError {
    let mb = MAX_TEXT_BYTES / (1024 * 1024);
    ApiError::new(
        ApiErrorKind::InvalidParams,
        format!("{path}: larger than {mb} MB"),
    )
}

fn io(message: String) -> ApiError {
    ApiError::new(ApiErrorKind::SceneIo, message)
}

pub(crate) fn methods() -> Vec<MethodInfo> {
    vec![MethodInfo::of::<FileRead>(), MethodInfo::of::<FileWrite>()]
}
