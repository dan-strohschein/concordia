//! Module load failures surfaced in API errors: a script module that failed to load shows up
//! later as an unknown component or type, so errors of that kind carry the load failure as
//! their cause (`data.load_errors`), whichever caller (MCP, CLI, editor) made the request.

use serde_json::json;

use crate::engine::Engine;
use crate::error::{ApiError, ApiErrorKind};

/// Message fragments of errors a missing (unloaded) type explains.
const MISSING_TYPE: [&str; 4] = [
    "unknown component",
    "not a registered type",
    "unknown type",
    "not registered",
];

/// `error` with the engine's module load failures appended as its cause, when it could be
/// their symptom and doesn't already say so.
pub(crate) fn explain(engine: &Engine, error: ApiError) -> ApiError {
    let failures = engine.load_errors();
    let Some(first) = failures.first() else {
        return error;
    };
    let told = failures
        .iter()
        .any(|f| error.message.contains(f.as_str()) || f.contains(error.message.as_str()));
    if !could_be_symptom(&error) || told {
        return error;
    }
    let more = match failures.len() {
        1 => String::new(),
        n => format!(" (and {} more, see data.load_errors)", n - 1),
    };
    let message = format!(
        "{}; a module failed to load, which may be why: {first}{more}",
        error.message
    );
    ApiError {
        message,
        ..error
    }
    .suggest(["fix the module that failed to load (data.load_errors), rebuild it, then call script.reload".to_owned()])
    .with("load_errors", json!(failures))
}

fn could_be_symptom(error: &ApiError) -> bool {
    matches!(
        error.kind,
        ApiErrorKind::ComponentNotRegistered
            | ApiErrorKind::SceneParse
            | ApiErrorKind::ScriptFailed
    ) || MISSING_TYPE.iter().any(|m| error.message.contains(m))
}
