//! Suites: assertions in the Godot runner's message format, the zero-assertion and error-log
//! rules, and results files for `translate.verify` and `translate.mark`.

use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use tracing_subscriber::layer::SubscriberExt;

/// The variable naming the folder results are written to (`port/oracle/results`).
pub const RESULTS_ENV: &str = "CONCORDIA_ORACLE_RESULTS";

/// One label's outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LabelResult {
    /// The suite.
    pub suite: String,
    /// The label.
    pub label: String,
    /// Assertions run.
    pub assertions: u32,
    /// Assertions failed (and disallowed errors).
    pub failures: u32,
    /// It passed: no failures, and at least one assertion.
    pub passed: bool,
    /// Failure lines in the runner's format.
    pub messages: Vec<String>,
}

/// Why a result can't be written.
#[derive(Debug, thiserror::Error)]
pub enum HarnessError {
    /// A suite or label can't name a file.
    #[error("{0:?} can't name a results file: use a name without path separators")]
    BadName(String),
    /// Writing failed.
    #[error("{path}: {message}")]
    Io {
        /// The file.
        path: String,
        /// The error.
        message: String,
    },
}

/// Errors logged during a label, and the substrings allowed so far.
#[derive(Debug, Default)]
struct Logged {
    allowed: Vec<String>,
    errors: Vec<String>,
}

/// One label's assertions (`Suite::new`, or the closure of [`run`]).
#[derive(Debug, Clone)]
pub struct Suite {
    suite: String,
    label: String,
    assertions: u32,
    messages: Vec<String>,
    logged: Arc<Mutex<Logged>>,
}

impl Suite {
    /// A new label in `suite`.
    pub fn new(suite: &str, label: &str) -> Self {
        Self {
            suite: suite.into(),
            label: label.into(),
            assertions: 0,
            messages: Vec::new(),
            logged: Arc::default(),
        }
    }

    fn assert(&mut self, ok: bool, message: impl FnOnce() -> String) {
        self.assertions += 1;
        if !ok {
            let line = format!("[{}] {}: {}", self.suite, self.label, message());
            self.messages.push(line);
        }
    }

    /// `check(condition, message)`.
    pub fn check(&mut self, condition: bool, message: &str) {
        self.assert(condition, || message.to_owned());
    }

    /// `equal(actual, expected, message)`.
    pub fn equal<T: PartialEq + Display>(&mut self, actual: T, expected: T, message: &str) {
        self.assert(actual == expected, || {
            format!("{message} — expected {expected}, got {actual}")
        });
    }

    /// `not_equal(actual, other, message)`.
    pub fn not_equal<T: PartialEq + Display>(&mut self, actual: T, other: T, message: &str) {
        self.assert(actual != other, || {
            format!("{message} — expected not {other}, got {actual}")
        });
    }

    /// `is_true(value, message)`.
    pub fn is_true(&mut self, value: bool, message: &str) {
        self.assert(value, || format!("{message} — expected true, got false"));
    }

    /// `is_false(value, message)`.
    pub fn is_false(&mut self, value: bool, message: &str) {
        self.assert(!value, || format!("{message} — expected false, got true"));
    }

    /// `not_null(value, message)`.
    pub fn not_null<T>(&mut self, value: Option<T>, message: &str) {
        self.assert(value.is_some(), || {
            format!("{message} — expected a value, got null")
        });
    }

    /// `greater(actual, bound, message)`.
    pub fn greater<T: PartialOrd + Display>(&mut self, actual: T, bound: T, message: &str) {
        self.assert(actual > bound, || {
            format!("{message} — expected more than {bound}, got {actual}")
        });
    }

    /// `in_range(actual, low, high, message)`: inclusive.
    pub fn in_range<T: PartialOrd + Display>(&mut self, actual: T, low: T, high: T, message: &str) {
        self.assert(actual >= low && actual <= high, || {
            format!("{message} — expected {low}..{high}, got {actual}")
        });
    }

    /// `allow_error(substring)`: later error logs containing it don't fail the label.
    pub fn allow_error(&mut self, substring: &str) {
        lock(&self.logged).allowed.push(substring.to_owned());
    }

    /// The outcome: failed assertions and disallowed error logs fail it, and so does having no
    /// assertions.
    pub fn finish(self) -> LabelResult {
        let mut messages = self.messages;
        let prefix = format!("[{}] {}", self.suite, self.label);
        let errors = std::mem::take(&mut lock(&self.logged).errors);
        let mut failures = u32::try_from(messages.len()).unwrap_or(u32::MAX);
        for e in errors {
            messages.push(format!("{prefix}: error logged: {e}"));
            failures = failures.saturating_add(1);
        }
        if self.assertions == 0 {
            messages.push(format!("{prefix}: no assertions"));
        }
        LabelResult {
            passed: messages.is_empty(),
            suite: self.suite,
            label: self.label,
            assertions: self.assertions,
            failures,
            messages,
        }
    }
}

fn lock(m: &Mutex<Logged>) -> MutexGuard<'_, Logged> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Records `error`-level events while a label runs.
struct ErrorLayer(Arc<Mutex<Logged>>);

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for ErrorLayer {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        if *event.metadata().level() != tracing::Level::ERROR {
            return;
        }
        let mut message = MessageText(String::new());
        event.record(&mut message);
        let mut logged = lock(&self.0);
        if !logged
            .allowed
            .iter()
            .any(|a| message.0.contains(a.as_str()))
        {
            logged.errors.push(message.0);
        }
    }
}

/// An event's `message` field.
struct MessageText(String);

impl tracing::field::Visit for MessageText {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        }
    }
}

/// Runs `body` as `suite`'s `label`, counting error logs on this thread.
pub fn run(suite: &str, label: &str, body: impl FnOnce(&mut Suite)) -> LabelResult {
    let mut s = Suite::new(suite, label);
    let subscriber = tracing_subscriber::registry().with(ErrorLayer(Arc::clone(&s.logged)));
    tracing::subscriber::with_default(subscriber, || body(&mut s));
    s.finish()
}

/// [`run`] for a `#[test]`: writes the result under `$CONCORDIA_ORACLE_RESULTS` when set, then
/// panics with the runner's lines if the label failed.
pub fn oracle(suite: &str, label: &str, body: impl FnOnce(&mut Suite)) {
    let result = run(suite, label, body);
    if let Some(dir) = std::env::var_os(RESULTS_ENV)
        && let Err(e) = write_result(Path::new(&dir), &result)
    {
        panic!("{e}");
    }
    assert!(result.passed, "{}", result.messages.join("\n"));
}

/// Writes `result` to `<dir>/<suite>/<label as snake_case>.json`.
pub fn write_result(dir: &Path, result: &LabelResult) -> Result<PathBuf, HarnessError> {
    let suite = &result.suite;
    if suite.trim().is_empty() || suite.contains(['/', '\\']) || suite.starts_with('.') {
        return Err(HarnessError::BadName(suite.clone()));
    }
    let file = snake(&result.label);
    if file.is_empty() {
        return Err(HarnessError::BadName(result.label.clone()));
    }
    let folder = dir.join(suite);
    let path = folder.join(format!("{file}.json"));
    let io = |e: std::io::Error| HarnessError::Io {
        path: path.display().to_string(),
        message: e.to_string(),
    };
    std::fs::create_dir_all(&folder).map_err(io)?;
    let text = serde_json::to_string_pretty(result).map_err(|e| HarnessError::Io {
        path: path.display().to_string(),
        message: e.to_string(),
    })?;
    std::fs::write(&path, text).map_err(io)?;
    Ok(path)
}

/// `Crits double the damage!` → `crits_double_the_damage`.
fn snake(label: &str) -> String {
    let mut out = String::new();
    for c in label.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
    }
    out.trim_end_matches('_').to_owned()
}
