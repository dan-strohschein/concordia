//! `translate.oracle`: the Godot runner's baseline (from captured output, or by running the
//! installed Godot) and trace conversion into a replay and playtest.

use std::path::Path;

use concordia_api::{ApiError, CallCtx, Engine, Method};
use concordia_command::Actor;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::files::{BASELINE, folder, invalid, read, write_files};
use crate::oracle::parse_runner_output;
use crate::trace::{TraceBindings, Unconverted, convert, read_godot_trace};

/// Record Godot's oracle: parse the GDScript test runner's output (captured, or by running the installed Godot headless) into port/oracle/baseline.ron, and/or convert a Godot behaviour trace into port/oracle/<name>.replay.ron (inputs) plus <name>.playtest.ron (assertions) and <name>.expected.ron. Never needs an API key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TranslateOracle;

/// How to get the runner's output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct BaselineRequest {
    /// Captured runner output (a project-relative or absolute file).
    pub output: Option<String>,
    /// Or run Godot: its binary.
    pub godot: Option<String>,
    /// With godot: the Godot project folder.
    pub source: Option<String>,
    /// With godot: arguments after `--headless --path <source>`, e.g. ["-s", "res://tests/runner.gd"].
    #[serde(default)]
    pub args: Vec<String>,
}

/// A trace to convert.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct TraceRequest {
    /// The trace capture (JSON; project-relative or absolute).
    pub trace: String,
    /// The scripted inputs (`<tick> <action> press|release` lines), if any.
    pub inputs: Option<String>,
    /// The bindings (`.bindings.ron`).
    pub bindings: String,
    /// The output name under port/oracle.
    pub name: String,
}

/// `translate.oracle` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct TranslateOracleParams {
    /// Record the baseline.
    pub baseline: Option<BaselineRequest>,
    /// Convert a trace.
    pub trace: Option<TraceRequest>,
    /// Who is recording.
    pub actor: Option<Actor>,
}

/// `translate.oracle` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TranslateOracleResult {
    /// The baseline's path, if written.
    pub baseline: Option<String>,
    /// Suites in it.
    pub suites: u32,
    /// The replay's path, if a trace was converted.
    pub replay: Option<String>,
    /// The playtest's path.
    pub playtest: Option<String>,
    /// Assertions in it.
    pub assertions: u32,
    /// Trace keys with no assertion, and why.
    pub unconverted: Vec<Unconverted>,
}

impl Method for TranslateOracle {
    const NAME: &'static str = "translate.oracle";
    const MUTATES: bool = true;
    type Params = TranslateOracleParams;
    type Result = TranslateOracleResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: TranslateOracleParams,
    ) -> Result<TranslateOracleResult, ApiError> {
        if p.baseline.is_none() && p.trace.is_none() {
            return Err(invalid("give a baseline, a trace, or both").at("/baseline"));
        }
        let mut out = TranslateOracleResult {
            baseline: None,
            suites: 0,
            replay: None,
            playtest: None,
            assertions: 0,
            unconverted: Vec::new(),
        };
        let mut files = Vec::new();
        if let Some(b) = &p.baseline {
            let baseline = parse_runner_output(&runner_output(engine, b)?)
                .map_err(|e| invalid(e).at("/baseline"))?;
            out.suites = u32::try_from(baseline.suites.len()).unwrap_or(u32::MAX);
            out.baseline = Some(BASELINE.into());
            files.push((BASELINE.to_owned(), baseline.to_ron().map_err(invalid)?));
        }
        if let Some(t) = &p.trace {
            trace(engine, t, &mut out, &mut files)?;
        }
        write_files(engine, ctx, Self::NAME, &files)?;
        Ok(out)
    }
}

/// The runner's output: the captured file, or Godot's stdout.
fn runner_output(engine: &Engine, b: &BaselineRequest) -> Result<String, ApiError> {
    match (&b.output, &b.godot) {
        (Some(output), None) => read(engine, output, "/baseline/output"),
        (None, Some(godot)) => {
            let source = b
                .source
                .as_deref()
                .ok_or_else(|| invalid("running Godot needs source").at("/baseline/source"))?;
            run_godot(Path::new(godot), &folder(engine, source)?, &b.args)
        }
        _ => Err(invalid("give output or godot (not both)").at("/baseline")),
    }
}

/// Runs `godot --headless --path <source> <args>` and returns its stdout.
fn run_godot(godot: &Path, source: &Path, args: &[String]) -> Result<String, ApiError> {
    let out = std::process::Command::new(godot)
        .arg("--headless")
        .arg("--path")
        .arg(source)
        .args(args)
        .output()
        .map_err(|e| invalid(format!("{}: {e}", godot.display())).at("/baseline/godot"))?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn trace(
    engine: &Engine,
    t: &TraceRequest,
    out: &mut TranslateOracleResult,
    files: &mut Vec<(String, String)>,
) -> Result<(), ApiError> {
    let name_ok = !t.name.is_empty()
        && t.name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if !name_ok {
        return Err(invalid(format!(
            "trace name {:?}: use letters, digits, _ and -",
            t.name
        ))
        .at("/trace/name"));
    }
    let inputs = t
        .inputs
        .as_deref()
        .map(|i| read(engine, i, "/trace/inputs"))
        .transpose()?;
    let trace = read_godot_trace(&read(engine, &t.trace, "/trace/trace")?, inputs.as_deref())
        .map_err(|e| invalid(e).at("/trace/trace"))?;
    let bindings = TraceBindings::read(&read(engine, &t.bindings, "/trace/bindings")?)
        .map_err(|e| invalid(e).at("/trace/bindings"))?;
    let stem = format!("port/oracle/{}", t.name);
    let replay_path = format!("{stem}.replay.ron");
    let converted =
        convert(&trace, &bindings, &replay_path).map_err(|e| invalid(e).at("/trace"))?;
    let doc = |e: concordia_scene::SceneError| invalid(e);
    files.push((
        replay_path.clone(),
        concordia_replay::write_replay(&converted.replay).map_err(invalid)?,
    ));
    files.push((
        format!("{stem}.playtest.ron"),
        concordia_scene::write_document(&converted.playtest).map_err(doc)?,
    ));
    files.push((
        format!("{stem}.expected.ron"),
        converted.expectations.to_ron().map_err(invalid)?,
    ));
    out.assertions = u32::try_from(converted.playtest.assertions.len()).unwrap_or(u32::MAX);
    out.replay = Some(replay_path);
    out.playtest = Some(format!("{stem}.playtest.ron"));
    out.unconverted = converted.unconverted;
    Ok(())
}
