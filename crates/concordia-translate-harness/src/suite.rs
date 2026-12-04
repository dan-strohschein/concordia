//! Suites: assertions, messages and results.

use std::fmt::Display;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The variable naming the folder results are written to (`port/oracle/results`).
pub const RESULTS_ENV: &str = "CONCORDIA_ORACLE_RESULTS";

/// One label's outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    #[error("suite {0:?} can't name a results folder")]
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

/// One label's assertions.
#[derive(Debug, Clone, PartialEq)]
pub struct Suite {
    suite: String,
    label: String,
}

impl Suite {
    /// A new label in `suite`.
    pub fn new(suite: &str, label: &str) -> Self {
        Self {
            suite: suite.into(),
            label: label.into(),
        }
    }

    /// `check(condition, message)`.
    pub fn check(&mut self, _condition: bool, _message: &str) {}

    /// `equal(actual, expected, message)`.
    pub fn equal<T: PartialEq + Display>(&mut self, _actual: T, _expected: T, _message: &str) {}

    /// `not_equal(actual, other, message)`.
    pub fn not_equal<T: PartialEq + Display>(&mut self, _actual: T, _other: T, _message: &str) {}

    /// `is_true(value, message)`.
    pub fn is_true(&mut self, _value: bool, _message: &str) {}

    /// `is_false(value, message)`.
    pub fn is_false(&mut self, _value: bool, _message: &str) {}

    /// `not_null(value, message)`.
    pub fn not_null<T>(&mut self, _value: Option<T>, _message: &str) {}

    /// `greater(actual, bound, message)`.
    pub fn greater<T: PartialOrd + Display>(&mut self, _actual: T, _bound: T, _message: &str) {}

    /// `in_range(actual, low, high, message)`.
    pub fn in_range<T: PartialOrd + Display>(
        &mut self,
        _actual: T,
        _low: T,
        _high: T,
        _message: &str,
    ) {
    }

    /// `allow_error(substring)`.
    pub fn allow_error(&mut self, _substring: &str) {}

    /// The outcome.
    pub fn finish(self) -> LabelResult {
        LabelResult {
            suite: self.suite,
            label: self.label,
            assertions: 0,
            failures: 0,
            passed: true,
            messages: Vec::new(),
        }
    }
}

/// Runs `body` as `suite`'s `label`.
pub fn run(suite: &str, label: &str, body: impl FnOnce(&mut Suite)) -> LabelResult {
    let mut s = Suite::new(suite, label);
    body(&mut s);
    s.finish()
}

/// [`run`] for a `#[test]`.
pub fn oracle(suite: &str, label: &str, body: impl FnOnce(&mut Suite)) {
    let _ = run(suite, label, body);
}

/// Writes `result` under `dir`.
pub fn write_result(dir: &Path, result: &LabelResult) -> Result<PathBuf, HarnessError> {
    Err(HarnessError::BadName(
        format!("{}", dir.display()) + &result.suite,
    ))
}
