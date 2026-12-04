//! The gate's report: each check in order with its problems.

use std::fmt;

/// One check's outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckOutcome {
    /// The check, e.g. "import".
    pub name: &'static str,
    /// What failed (none: it passed).
    pub problems: Vec<String>,
}

/// Every check the gate ran.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GateReport {
    /// The checks, in the order they ran.
    pub checks: Vec<CheckOutcome>,
}

impl GateReport {
    /// Records a check.
    pub fn push(&mut self, name: &'static str, problems: Vec<String>) {
        debug_assert!(!name.is_empty(), "a check needs a name");
        self.checks.push(CheckOutcome { name, problems });
    }

    /// The gate passed: it ran checks, and none has a problem.
    pub fn passed(&self) -> bool {
        !self.checks.is_empty() && self.checks.iter().all(|c| c.problems.is_empty())
    }
}

impl fmt::Display for GateReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.checks.is_empty() {
            return writeln!(f, "the private gate ran no checks");
        }
        for check in &self.checks {
            let verdict = if check.problems.is_empty() {
                "PASS"
            } else {
                "FAIL"
            };
            writeln!(f, "{verdict} {}", check.name)?;
            for problem in &check.problems {
                writeln!(f, "  - {problem}")?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_report_never_passes() {
        let report = GateReport::default();
        assert!(!report.passed());
        assert_eq!(report.to_string(), "the private gate ran no checks\n");
    }

    #[test]
    fn one_problem_fails_the_gate_and_is_listed() {
        let mut report = GateReport::default();
        report.push("import", vec![]);
        assert!(report.passed());
        report.push("units", vec!["a.gd: Translated, not Verified".into()]);
        assert!(!report.passed());
        assert_eq!(
            report.to_string(),
            "PASS import\nFAIL units\n  - a.gd: Translated, not Verified\n"
        );
    }
}
