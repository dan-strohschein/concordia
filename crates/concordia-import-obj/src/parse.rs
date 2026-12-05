//! OBJ bytes → tobj models and materials. A missing or unreadable `.mtl` is a warning; a
//! malformed OBJ (or a parser panic) is an error.

use std::io::BufReader;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use concordia_assets::AssetError;

/// What tobj read: one model per object, group or `usemtl` run (file order), and the materials.
pub(crate) struct Parsed {
    pub(crate) models: Vec<tobj::Model>,
    pub(crate) materials: Vec<tobj::Material>,
}

/// Faces triangulated as fans, corners welded by (v, vt, vn), points and lines skipped.
fn options() -> tobj::LoadOptions {
    tobj::LoadOptions {
        single_index: true,
        triangulate: true,
        ignore_points: true,
        ignore_lines: true,
    }
}

/// Parses `bytes`, reading `mtllib` files through `read_relative`.
pub(crate) fn parse(
    bytes: &[u8],
    read_relative: &dyn Fn(&str) -> Result<Vec<u8>, AssetError>,
) -> Result<Parsed, String> {
    let text = std::str::from_utf8(bytes).map_err(|e| format!("not UTF-8 text: {e}"))?;
    let text = without_polylines(text);
    let loaded = guarded("the OBJ", || {
        tobj::load_obj_buf(&mut BufReader::new(text.as_bytes()), &options(), |path| {
            material_library(path, read_relative)
        })
    })?;
    let (models, materials) = loaded.map_err(|e| e.to_string())?;
    Ok(Parsed {
        models,
        // Only an error when every library failed, and each failure was already a warning.
        materials: materials.unwrap_or_default(),
    })
}

/// The text without `l` statements: tobj parses them as faces, so a polyline of three or more
/// vertices would become triangles.
fn without_polylines(text: &str) -> String {
    text.lines()
        .filter(|line| line.split_whitespace().next() != Some("l"))
        .flat_map(|line| [line, "\n"])
        .collect()
}

/// One `mtllib`'s materials; a missing or malformed file warns and gives none.
fn material_library(
    path: &Path,
    read_relative: &dyn Fn(&str) -> Result<Vec<u8>, AssetError>,
) -> tobj::MTLLoadResult {
    let name = path.to_string_lossy().replace('\\', "/");
    let parsed = read_relative(&name)
        .map_err(|e| e.to_string())
        .and_then(|bytes| {
            guarded("the MTL", || {
                tobj::load_mtl_buf(&mut BufReader::new(bytes.as_slice()))
            })?
            .map_err(|e| e.to_string())
        });
    parsed.map_err(|error| {
        tracing::warn!(target: "concordia::assets", library = %name, %error, "OBJ material library unusable; its materials are the default");
        tobj::LoadError::OpenFileFailed
    })
}

/// Runs a tobj call, turning a parser panic (it indexes unchecked on some bad input) into an error.
fn guarded<T>(what: &str, f: impl FnOnce() -> T) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(f))
        .map_err(|_| format!("{what} is malformed (the parser gave up)"))
}
