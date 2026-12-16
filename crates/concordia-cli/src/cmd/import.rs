//! `concordia import`: import files and print their asset references, or (M5 5.1)
//! `concordia import <format> <dir>`: import a whole source project through `import.run`, with a
//! licence summary (M5 5.13) that never blocks unless `--require-license-ack` asks it to.

use std::path::{Path, PathBuf};

use concordia_assets::AssetDb;
use concordia_core::id::SystemIdGen;
use concordia_interchange::IxFormat;
use concordia_interchange::{ImportReport, Severity, SourceRef};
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
    /// For a format import: show the licence report and wait for "yes" on stdin before importing.
    #[arg(long)]
    require_license_ack: bool,
    /// For a format import: compare against the local Fab cache (read-only; opt-in).
    #[arg(long)]
    scan_fab_cache: bool,
    /// The Fab cache folder (else `fab_cache` in import/licenses.toml); needs --scan-fab-cache.
    #[arg(long)]
    fab_cache: Option<PathBuf>,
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
    let licenses = json!({"scan_fab_cache": args.scan_fab_cache, "fab_cache": args.fab_cache});
    if args.require_license_ack {
        let mut params = json!({"format": format, "source": source});
        merge(&mut params, &licenses);
        let report = call("import.licenses", params)?;
        acknowledge(&report["report"], &args.dest)?;
    }
    let mut params = json!({"format": format, "source": source, "dest": args.dest, "actor": ACTOR});
    merge(&mut params, &licenses);
    let result = call("import.run", params)?;
    let blocked = match result["entries"]["blocked"].as_u64() {
        Some(n) if n > 0 => call("import.report", json!({"dest": args.dest}))?,
        _ => Value::Null,
    };
    print_run(&result);
    print_blocked(&blocked["report"]);
    Ok(())
}

/// One line per `Blocked` entry of `report` (an `import.report` report): where, and why.
fn print_blocked(report: &Value) {
    let Ok(report) = serde_json::from_value::<ImportReport>(report.clone()) else {
        return;
    };
    for entry in report
        .entries
        .iter()
        .filter(|e| e.severity == Severity::Blocked)
    {
        println!(
            "  blocked: {}: {}",
            location(&entry.source_ref),
            entry.message
        );
    }
}

/// An entry's source file, object and property, those that are set.
fn location(at: &SourceRef) -> String {
    let parts = [&at.file, &at.object, &at.property_path];
    let set: Vec<&str> = parts
        .iter()
        .map(|p| p.as_str())
        .filter(|p| !p.is_empty())
        .collect();
    match set.is_empty() {
        true => "(project)".to_owned(),
        false => set.join(" "),
    }
}

fn merge(params: &mut Value, extra: &Value) {
    if let (Some(p), Some(e)) = (params.as_object_mut(), extra.as_object()) {
        p.extend(e.clone());
    }
}

/// Prints the licence summary and waits for "yes" on stdin; anything else stops the import.
fn acknowledge(report: &Value, dest: &str) -> Result<(), Failure> {
    println!(
        "{} (the import writes {dest}/license-report.md)",
        license_line(&report["summary"])
    );
    println!("{}", report["notice"].as_str().unwrap_or_default());
    println!("Type yes to acknowledge the licence report and import:");
    let mut answer = String::new();
    std::io::stdin()
        .read_line(&mut answer)
        .map_err(|e| Failure::usage(format!("reading the acknowledgement: {e}")))?;
    if answer.trim().eq_ignore_ascii_case("yes") {
        return Ok(());
    }
    Err(Failure::usage(
        "the licence report was not acknowledged (--require-license-ack); nothing was imported",
    ))
}

/// "licences: N entries (family n, ...)".
fn license_line(summary: &Value) -> String {
    let origins: Vec<String> = summary["origins"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|o| {
                    format!(
                        "{} {}",
                        o["origin"].as_str().unwrap_or_default(),
                        o["entries"]
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    format!(
        "licences: {} entries ({})",
        summary["entries"],
        origins.join(", ")
    )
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
    let report = result["license_report"].as_str().unwrap_or_default();
    println!(
        "{}: {} (not legal advice; it decides nothing)",
        license_line(&result["licenses"]),
        report.replace(".ron", ".md")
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
