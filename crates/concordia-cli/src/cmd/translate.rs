//! `concordia translate <verb> [params]` (M5 5.7): the `translate.*` methods from the command line,
//! params and results as JSON, for porting without an agent harness or API key.

use std::path::PathBuf;

use serde_json::{Value, json};

use crate::Failure;

/// The CLI's actor in the command log.
const ACTOR: &str = "tool:cli";

/// A `translate.*` method.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Verb {
    /// Translation units and their status (`translate.list`).
    List,
    /// A script's structure and dependencies (`translate.inspect`).
    Inspect,
    /// Godot API and idiom mappings (`translate.map`).
    Map,
    /// Failing scaffolds for a script and its suites (`translate.scaffold`).
    Scaffold,
    /// Oracle parity and trace diffs (`translate.verify`); exits 1 when not ok.
    Verify,
    /// Move a unit's status or link its suites (`translate.mark`).
    Mark,
    /// Record Godot's baseline or convert a trace (`translate.oracle`).
    Oracle,
}

impl Verb {
    fn method(self) -> &'static str {
        match self {
            Self::List => "translate.list",
            Self::Inspect => "translate.inspect",
            Self::Map => "translate.map",
            Self::Scaffold => "translate.scaffold",
            Self::Verify => "translate.verify",
            Self::Mark => "translate.mark",
            Self::Oracle => "translate.oracle",
        }
    }

    fn mutates(self) -> bool {
        matches!(self, Self::Mark | Self::Oracle)
    }
}

/// `concordia translate` arguments.
#[derive(Debug, clap::Args)]
pub(crate) struct Args {
    /// The method.
    verb: Verb,
    /// Its params as a JSON object (default `{}`); see `concordia schema --method translate.<verb>`.
    params: Option<String>,
    /// Project root.
    #[arg(long, default_value = ".")]
    project: PathBuf,
}

pub(crate) fn run(args: &Args) -> Result<(), Failure> {
    let mut params = parse_params(args.params.as_deref())?;
    let mut engine = super::project_engine(&args.project)?;
    let session = engine.open_session();
    if args.verb.mutates() {
        if let Some(map) = params.as_object_mut() {
            map.entry("actor").or_insert_with(|| json!(ACTOR));
        }
        // Mutations need an open scene; this one only carries the transaction and is never saved.
        engine
            .call(
                session,
                "scene.new",
                json!({"path": "port/cli-translate.scene.ron", "name": "translate", "actor": ACTOR}),
            )
            .map_err(|e| super::api_failure(&e))?;
    }
    let result = engine
        .call(session, args.verb.method(), params)
        .map_err(|e| super::api_failure(&e))?;
    let text = serde_json::to_string_pretty(&result)
        .map_err(|e| Failure::usage(format!("printing the result: {e}")))?;
    println!("{text}");
    if args.verb == Verb::Verify && result["ok"] == json!(false) {
        return Err(Failure::usage(String::new()));
    }
    Ok(())
}

/// The params: a JSON object.
fn parse_params(text: Option<&str>) -> Result<Value, Failure> {
    let value: Value = match text {
        None => json!({}),
        Some(t) => serde_json::from_str(t)
            .map_err(|e| Failure::usage(format!("params are not JSON: {e}")))?,
    };
    if !value.is_object() {
        return Err(Failure::usage("params must be a JSON object"));
    }
    Ok(value)
}
