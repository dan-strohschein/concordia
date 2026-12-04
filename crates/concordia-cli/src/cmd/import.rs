//! `concordia import`: import files and print their asset references, or (M5 5.1)
//! `concordia import <format> <dir>`: import a whole source project through `import.run`.

use std::path::{Path, PathBuf};

use concordia_assets::AssetDb;
use concordia_core::id::SystemIdGen;
use concordia_interchange::IxFormat;
use serde_json::{Value, json};

use crate::Failure;

/// The CLI's actor in the command log.
const ACTOR: &str = "tool:cli";

/// `concordia import` arguments.
#[derive(Debug, clap::Args)]
pub(crate) struct Args {
    /// Project root.
    #[arg(long, default_value = ".")]
    project: PathBuf,
    /// For a format import, the project-relative folder it writes under.
    #[arg(long, default_value = "imported")]
    dest: String,
    /// Project-relative source files, or a source format (e.g. `interchange`) and its folder.
    #[arg(required = true)]
    paths: Vec<PathBuf>,
}

pub(crate) fn run(args: &Args) -> Result<(), Failure> {
    match format_import(args) {
        Some((format, source)) => import_format(args, format, source),
        None => import_files(args),
    }
}

/// `(format, folder)` when the arguments name a registered format and an existing folder.
fn format_import(args: &Args) -> Option<(&str, &Path)> {
    let [format, source] = &args.paths[..] else {
        return None;
    };
    let format = format.to_str()?;
    let known = format == concordia_interchange::InterchangeFormat.name()
        || concordia_app::import_formats()
            .iter()
            .any(|f| f.name() == format);
    let folder = match source.is_absolute() {
        true => source.clone(),
        false => args.project.join(source),
    };
    (known && folder.is_dir()).then_some((format, source.as_path()))
}

fn import_format(args: &Args, format: &str, source: &Path) -> Result<(), Failure> {
    let mut engine = super::project_engine(&args.project)?;
    let session = engine.open_session();
    let mut call = |method: &str, params: Value| {
        engine
            .call(session, method, params)
            .map_err(|e| super::api_failure(&e))
    };
    // Mutations need an open scene; this one only carries the transaction and is never saved.
    call(
        "scene.new",
        json!({"path": format!("{}/cli-import.scene.ron", args.dest), "name": "import", "actor": ACTOR}),
    )?;
    let source = std::path::absolute(args.project.join(source))
        .map_err(|e| Failure::usage(format!("{}: {e}", source.display())))?;
    let result = call(
        "import.run",
        json!({"format": format, "source": source, "dest": args.dest, "actor": ACTOR}),
    )?;
    print_run(&result);
    Ok(())
}

/// One line of counts, one of report severities, and where the report is.
fn print_run(result: &Value) {
    let s = &result["summary"];
    let e = &result["entries"];
    println!(
        "{} files written: {} scenes, {} prefabs, {} materials, {} assets, {} entities",
        result["files_written"],
        s["scenes"],
        s["prefabs"],
        s["materials"],
        s["assets"],
        s["entities"]
    );
    println!(
        "report: {} ({} info, {} approximated, {} dropped, {} needs agent, {} blocked)",
        result["report"].as_str().unwrap_or_default(),
        e["info"],
        e["approximated"],
        e["dropped"],
        e["needs_agent"],
        e["blocked"]
    );
    println!(
        "provenance: {}",
        result["provenance"].as_str().unwrap_or_default()
    );
}

fn import_files(args: &Args) -> Result<(), Failure> {
    let mut db = AssetDb::new(&args.project, Box::new(SystemIdGen))
        .map_err(|e| Failure::usage(e.to_string()))?;
    for importer in concordia_app::asset_importers() {
        db.register(importer);
    }
    for path in &args.paths {
        let report = db.import(path).map_err(|e| Failure::usage(e.to_string()))?;
        let state = if report.cached {
            "unchanged"
        } else {
            "imported"
        };
        println!(
            "{} asset:{} ({state}, {} sub-assets)",
            path.display(),
            report.id,
            report.sub_assets.len()
        );
    }
    Ok(())
}
