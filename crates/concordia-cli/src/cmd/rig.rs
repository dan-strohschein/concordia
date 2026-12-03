//! `concordia rig validate` (M12 12.9): `rig.validate` from the command line.

use std::path::PathBuf;

use concordia_api::ApiErrorKind;
use serde_json::{Value, json};

use crate::Failure;

/// `concordia rig` arguments.
#[derive(Debug, clap::Args)]
pub(crate) struct RigArgs {
    #[command(subcommand)]
    command: RigCommand,
}

#[derive(Debug, clap::Subcommand)]
enum RigCommand {
    /// Check a .rig.ron rig without a GPU: prints `file:path: message` per problem, the path a
    /// JSON Pointer into the rig, and warnings on stderr (exit 0 valid, 1 problems, 2 when it
    /// can't be checked).
    Validate(ValidateArgs),
}

#[derive(Debug, clap::Args)]
struct ValidateArgs {
    /// The rig, project-relative, e.g. assets/anim/rigs/hero.rig.ron.
    path: String,
    /// Print the result object as JSON.
    #[arg(long)]
    json: bool,
    /// Project root.
    #[arg(long, default_value = ".")]
    project: PathBuf,
}

pub(crate) fn run(args: &RigArgs) -> Result<(), Failure> {
    let RigCommand::Validate(a) = &args.command;
    let mut engine = super::project_engine(&a.project).map_err(cannot_check)?;
    let session = engine.open_session();
    let result = engine
        .call(session, "rig.validate", json!({"path": a.path}))
        .map_err(|e| match e.kind {
            ApiErrorKind::MethodNotFound => Failure {
                code: 2,
                message: "the project has no [rig] module; add a [rig] table to concordia.toml"
                    .to_owned(),
            },
            _ => cannot_check(super::api_failure(&e)),
        })?;
    if a.json {
        println!("{result}");
    } else {
        print_report(&a.path, &result);
    }
    match result["ok"].as_bool() {
        Some(true) => Ok(()),
        _ => Err(Failure {
            code: 1,
            message: String::new(),
        }),
    }
}

/// One line per diagnostic, then a summary.
fn print_report(file: &str, result: &Value) {
    let empty = Vec::new();
    let diagnostics = result["diagnostics"].as_array().unwrap_or(&empty);
    for d in diagnostics {
        println!("{}", diagnostic_line(file, d));
    }
    for w in result["warnings"].as_array().unwrap_or(&empty) {
        eprintln!("{}", warning_line(file, w));
    }
    if let Some(note) = result["note"].as_str() {
        eprintln!("note: {note}");
    }
    match diagnostics.len() {
        0 => println!(
            "ok  {file}: {} unit(s), {} control(s)",
            result["units"].as_array().map_or(0, Vec::len),
            result["controls"].as_array().map_or(0, Vec::len)
        ),
        n => eprintln!("{n} problem(s)"),
    }
}

/// `file:path: warning: message (suggestion)`.
fn warning_line(file: &str, w: &Value) -> String {
    let line = diagnostic_line(file, w);
    let at = format!("{file}:{}: ", w["path"].as_str().unwrap_or_default());
    line.replacen(&at, &format!("{at}warning: "), 1)
}

/// `file:path: message (suggestion)`.
fn diagnostic_line(file: &str, d: &Value) -> String {
    let mut line = format!(
        "{file}:{}: {}",
        d["path"].as_str().unwrap_or_default(),
        d["message"].as_str().unwrap_or_default()
    );
    if let Some(fix) = d["suggestion"].as_str() {
        line.push_str(&format!(" ({fix})"));
    }
    line
}

fn cannot_check(f: Failure) -> Failure {
    Failure { code: 2, ..f }
}
