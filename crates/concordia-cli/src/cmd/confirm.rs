//! A human's confirmation for `concordia plugin approve|grant|revoke` (review fix S2, ADR-0141):
//! the CLI shows what changes and the human types the plugin id at a terminal. Without one it
//! refuses. The gate and the CLI tests confirm through `concordia_evolve`'s test stand-in.

use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;

use concordia_evolve::{CONFIRM_ENV, PluginId, check_test_confirmation};

use crate::Failure;

/// How this run confirms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Confirmer {
    /// A human at an interactive terminal types the plugin id.
    Terminal,
    /// The test stand-in matched the project's secret.
    Test,
}

impl Confirmer {
    /// Decides before any work is done: the test stand-in when it is set (and must match),
    /// else a terminal on stdin and stderr, else a refusal.
    pub(crate) fn detect(root: &Path, verb: &str) -> Result<Self, Failure> {
        if let Some(given) = std::env::var_os(CONFIRM_ENV) {
            let given = given.to_string_lossy();
            return check_test_confirmation(root, &given)
                .map(|()| Self::Test)
                .map_err(|e| refusal(verb, &format!("{e}; ")));
        }
        match std::io::stdin().is_terminal() && std::io::stderr().is_terminal() {
            true => Ok(Self::Terminal),
            false => Err(refusal(verb, "")),
        }
    }

    /// Shows `summary`, then asks the human to type `id`; anything else aborts with no change.
    pub(crate) fn confirm(self, verb: &str, id: &PluginId, summary: &str) -> Result<(), Failure> {
        if self == Self::Test {
            return Ok(());
        }
        let mut err = std::io::stderr().lock();
        let asked = write!(
            err,
            "{summary}\nType the plugin id ({id}) to {verb} it, or anything else to cancel: "
        )
        .and_then(|()| err.flush());
        asked.map_err(|e| Failure::usage(format!("cannot ask for confirmation: {e}")))?;
        let mut typed = String::new();
        std::io::stdin()
            .lock()
            .read_line(&mut typed)
            .map_err(|e| Failure::usage(format!("cannot read the confirmation: {e}")))?;
        match typed.trim() == id.as_str() {
            true => Ok(()),
            false => Err(Failure::usage(format!(
                "not confirmed: you did not type {id}; nothing changed"
            ))),
        }
    }
}

/// The refusal when no human can confirm; it never names a way around the check.
fn refusal(verb: &str, why: &str) -> Failure {
    Failure::usage(format!(
        "`concordia plugin {verb}` needs a human: {why}run this yourself in a terminal. It shows \
         what will change and asks you to type the plugin id. Agents may not run it (ADR-0141); \
         nothing changed"
    ))
}
