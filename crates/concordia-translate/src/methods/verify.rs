//! `translate.verify`: oracle parity for a unit, and per-assertion diffs for a converted trace's
//! playtest (run through `assert.eval`).

use std::collections::BTreeMap;

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, Method};
use concordia_reflect::Reflect;
use concordia_replay::{AssertEvalResult, AssertStatus};
use concordia_translate_harness::LabelResult;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::files::{RESULTS, baseline, invalid, read, read_unit};
use crate::trace::Expectations;
use crate::unit::TranslationUnit;

/// Check a translation: a unit's oracle suites against the Godot baseline (green, with at least as many assertions), and/or a converted trace's playtest (assert.eval over its replay), with each assertion's expected and actual values and their difference.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TranslateVerify;

/// `translate.verify` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct TranslateVerifyParams {
    /// A unit id: check its oracle suites' parity.
    pub unit: Option<String>,
    /// A `.playtest.ron` from `translate.oracle` (its scene must be open).
    pub playtest: Option<String>,
}

/// One oracle suite against the baseline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SuiteParity {
    /// The suite.
    pub suite: String,
    /// Assertions in the Godot baseline.
    pub baseline: Option<u32>,
    /// Assertions the translated suite ran.
    pub assertions: u32,
    /// Every label passed.
    pub passed: bool,
    /// What stops parity, if anything.
    pub problem: Option<String>,
}

/// One assertion's outcome with its numbers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AssertionDiff {
    /// The assertion.
    pub assertion: String,
    /// passed, failed, undecided or error.
    pub status: AssertStatus,
    /// The trace frame it checks.
    pub tick: Option<u64>,
    /// What it reads.
    pub subject: Option<String>,
    /// Godot's value.
    pub expected: Option<f64>,
    /// The engine's value.
    pub actual: Option<f64>,
    /// actual − expected.
    pub diff: Option<f64>,
    /// The allowed difference.
    pub tolerance: Option<f64>,
    /// The evaluator's witness.
    pub witness: BTreeMap<String, Value>,
}

/// `translate.verify` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TranslateVerifyResult {
    /// Everything checked passed.
    pub ok: bool,
    /// Suite parity (with unit).
    pub suites: Vec<SuiteParity>,
    /// Assertion diffs (with playtest).
    pub assertions: Vec<AssertionDiff>,
    /// Assertions passed.
    pub passed: u32,
    /// Assertions not passed.
    pub failed: u32,
}

impl Method for TranslateVerify {
    const NAME: &'static str = "translate.verify";
    const MUTATES: bool = false;
    type Params = TranslateVerifyParams;
    type Result = TranslateVerifyResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: TranslateVerifyParams,
    ) -> Result<TranslateVerifyResult, ApiError> {
        if p.unit.is_none() && p.playtest.is_none() {
            return Err(invalid("give a unit, a playtest, or both").at("/unit"));
        }
        let suites = match &p.unit {
            Some(id) => suite_parity(engine, &read_unit(engine, id)?)?,
            None => Vec::new(),
        };
        let assertions = match &p.playtest {
            Some(path) => diffs(engine, ctx, path)?,
            None => Vec::new(),
        };
        let passed = assertions
            .iter()
            .filter(|a| a.status == AssertStatus::passed)
            .count();
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        Ok(TranslateVerifyResult {
            ok: suites.iter().all(|s| s.problem.is_none()) && passed == assertions.len(),
            passed: count(passed),
            failed: count(assertions.len() - passed),
            suites,
            assertions,
        })
    }
}

/// Why `unit` isn't at parity (empty when it is): its suites against the baseline, and its
/// playtests passing.
pub(super) fn parity_problems(
    engine: &mut Engine,
    ctx: &CallCtx,
    unit: &TranslationUnit,
) -> Result<Vec<String>, ApiError> {
    if unit.oracle_suites.is_empty() && unit.playtests.is_empty() {
        return Ok(vec![
            "no oracle suites or playtests are linked (translate.mark oracle_suites or playtests)"
                .into(),
        ]);
    }
    let mut problems: Vec<String> = suite_parity(engine, unit)?
        .into_iter()
        .filter_map(|s| s.problem)
        .collect();
    for path in &unit.playtests {
        let results = diffs(engine, ctx, path)?;
        let failed = results
            .iter()
            .filter(|a| a.status != AssertStatus::passed)
            .count();
        if failed > 0 || results.is_empty() {
            problems.push(format!(
                "{path}: {failed} of {} assertions don't pass",
                results.len()
            ));
        }
    }
    Ok(problems)
}

/// Each linked suite against the baseline.
fn suite_parity(engine: &Engine, unit: &TranslationUnit) -> Result<Vec<SuiteParity>, ApiError> {
    let baseline = baseline(engine)?;
    unit.oracle_suites
        .iter()
        .map(|suite| {
            let results = suite_results(engine, suite)?;
            let base = baseline
                .as_ref()
                .and_then(|b| b.suites.get(suite))
                .map(|s| s.assertions);
            let assertions = results.iter().map(|r| r.assertions).sum();
            let passed = !results.is_empty() && results.iter().all(|r| r.passed);
            let problem = problem(
                suite,
                baseline.is_some(),
                base,
                &results,
                assertions,
                passed,
            );
            Ok(SuiteParity {
                suite: suite.clone(),
                baseline: base,
                assertions,
                passed,
                problem,
            })
        })
        .collect()
}

fn problem(
    suite: &str,
    have_baseline: bool,
    base: Option<u32>,
    results: &[LabelResult],
    assertions: u32,
    passed: bool,
) -> Option<String> {
    if !have_baseline {
        return Some(format!(
            "{suite}: no Godot baseline (translate.oracle writes port/oracle/baseline.ron)"
        ));
    }
    let Some(base) = base else {
        return Some(format!("{suite}: not in the Godot baseline"));
    };
    if results.is_empty() {
        return Some(format!(
            "{suite}: no results (run the suites with CONCORDIA_ORACLE_RESULTS={RESULTS})"
        ));
    }
    if !passed {
        let failing: Vec<&str> = results
            .iter()
            .filter(|r| !r.passed)
            .map(|r| r.label.as_str())
            .collect();
        return Some(format!("{suite}: failing {failing:?}"));
    }
    (assertions < base)
        .then(|| format!("{suite}: {assertions} assertions < {base} in the Godot baseline"))
}

/// The harness's results for `suite`, by label.
fn suite_results(engine: &Engine, suite: &str) -> Result<Vec<LabelResult>, ApiError> {
    let dir = engine.project().join(RESULTS).join(suite);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Ok(Vec::new());
    };
    let mut files: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    files
        .iter()
        .map(|path| {
            let text = std::fs::read_to_string(path)
                .map_err(|e| invalid(format!("{}: {e}", path.display())))?;
            serde_json::from_str(&text).map_err(|e| invalid(format!("{}: {e}", path.display())))
        })
        .collect()
}

/// The playtest's assertions through `assert.eval`, joined with the conversion's expectations.
fn diffs(engine: &mut Engine, ctx: &CallCtx, path: &str) -> Result<Vec<AssertionDiff>, ApiError> {
    let expected: BTreeMap<String, crate::trace::Expectation> =
        match path.strip_suffix(".playtest.ron") {
            Some(stem)
                if engine
                    .project()
                    .join(format!("{stem}.expected.ron"))
                    .is_file() =>
            {
                let text = read(engine, &format!("{stem}.expected.ron"), "/playtest")?;
                Expectations::read(&text)
                    .map_err(invalid)?
                    .assertions
                    .into_iter()
                    .map(|e| (e.assertion.clone(), e))
                    .collect()
            }
            _ => BTreeMap::new(),
        };
    let value = engine.call(
        ctx.session,
        "assert.eval",
        serde_json::json!({"source": "scenario", "path": path, "force": true}),
    )?;
    let result: AssertEvalResult = serde_json::from_value(value)
        .map_err(|e| ApiError::new(ApiErrorKind::Internal, format!("assert.eval: {e}")))?;
    Ok(result
        .results
        .into_iter()
        .map(|r| {
            let e = expected.get(&r.assertion);
            let actual = e
                .and_then(|e| r.witness.get(&e.subject))
                .and_then(Value::as_f64);
            AssertionDiff {
                status: r.status,
                tick: e.map(|e| e.tick).or(r.decided_at),
                subject: e.map(|e| e.subject.clone()),
                expected: e.map(|e| e.expected),
                diff: e.zip(actual).map(|(e, a)| a - e.expected),
                actual,
                tolerance: e.map(|e| e.tolerance),
                witness: r.witness,
                assertion: r.assertion,
            }
        })
        .collect())
}
