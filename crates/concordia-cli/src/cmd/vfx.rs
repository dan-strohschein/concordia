//! `concordia vfx validate` (M11 11.11): `vfx.validate` from the command line.

use std::path::PathBuf;

use concordia_api::ApiErrorKind;
use serde_json::{Value, json};

use crate::Failure;

/// `concordia vfx` arguments.
#[derive(Debug, clap::Args)]
pub(crate) struct VfxArgs {
    #[command(subcommand)]
    command: VfxCommand,
}

#[derive(Debug, clap::Subcommand)]
enum VfxCommand {
    /// Check a .vfx.ron effect without a GPU: prints `file:line:col: message` per problem
    /// (exit 0 valid, 1 problems, 2 when it can't be checked).
    Validate(ValidateArgs),
}

#[derive(Debug, clap::Args)]
struct ValidateArgs {
    /// The effect, project-relative, e.g. assets/vfx/campfire.vfx.ron.
    path: String,
    /// Print the result object as JSON.
    #[arg(long)]
    json: bool,
    /// Project root.
    #[arg(long, default_value = ".")]
    project: PathBuf,
}

pub(crate) fn run(args: &VfxArgs) -> Result<(), Failure> {
    let VfxCommand::Validate(a) = &args.command;
    let mut engine = super::project_engine(&a.project).map_err(cannot_check)?;
    let session = engine.open_session();
    let result = engine
        .call(session, "vfx.validate", json!({"path": a.path}))
        .map_err(|e| match e.kind {
            ApiErrorKind::MethodNotFound => Failure {
                code: 2,
                message: "the project has no [vfx] module; add a [vfx] table to concordia.toml"
                    .to_owned(),
            },
            _ => cannot_check(super::api_failure(&e)),
        })?;
    if a.json {
        println!("{result}");
    } else {
        print_report(&result);
    }
    match result["ok"].as_bool() {
        Some(true) => Ok(()),
        _ => Err(Failure {
            code: 1,
            message: String::new(),
        }),
    }
}

/// One line per diagnostic, then the emitters or a count.
fn print_report(result: &Value) {
    let empty = Vec::new();
    let diagnostics = result["diagnostics"].as_array().unwrap_or(&empty);
    for d in diagnostics {
        println!("{}", diagnostic_line(d));
    }
    if let Some(note) = result["note"].as_str() {
        eprintln!("note: {note}");
    }
    match diagnostics.len() {
        0 => {
            for e in result["emitters"].as_array().unwrap_or(&empty) {
                println!(
                    "ok  {}: {} bytes per particle, capacity {}",
                    e["name"].as_str().unwrap_or_default(),
                    e["bytes_per_particle"],
                    e["capacity"]
                );
            }
        }
        n => eprintln!("{n} problem(s)"),
    }
}

/// `file:line:col: message (suggestion)`; compile messages already start with their position.
fn diagnostic_line(d: &Value) -> String {
    let message = d["message"].as_str().unwrap_or_default();
    let at = &d["location"];
    let position = format!(
        "{}:{}:{}: ",
        at["file"].as_str().unwrap_or_default(),
        at["line"],
        at["col"]
    );
    let mut line = match message.starts_with(&position) || at.is_null() {
        true => message.to_owned(),
        false => format!("{position}{message}"),
    };
    if let Some(fix) = d["suggestion"].as_str() {
        line.push_str(&format!(" ({fix})"));
    }
    line
}

fn cannot_check(f: Failure) -> Failure {
    Failure { code: 2, ..f }
}
