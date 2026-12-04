//! Scaffolds that fail first (M5 5.7): one `todo!` test per GDScript suite label, and a typed
//! Rust module skeleton per script; and (5.12) a Blueprint's `.graph.ron` skeletons, whose
//! placeholders fail checking. Translation is the agent's; these only start it red.

mod blueprint;
mod module;
mod names;

pub use blueprint::{Placeholder, Review, Skeleton, blueprint_skeletons};
pub use module::module;

use std::fmt::Write;

use crate::error::TranslateError;
use crate::gdscript::suite_groups;

/// A Rust test file for the GDScript suite `source` (runner name `suite`): one `#[test]` per
/// `test("label")` group, the label verbatim in a `#[doc]`, the GDScript (set-up first) as
/// comments, and `todo!("port: <label>")`.
pub fn suite(source: &str, suite: &str) -> Result<String, TranslateError> {
    if suite.trim().is_empty() {
        return Err(TranslateError::Scaffold("the suite needs a name".into()));
    }
    let groups = suite_groups(source)?;
    if groups.groups.is_empty() {
        return Err(TranslateError::Scaffold(format!(
            "suite {suite}: no test(\"label\") calls to scaffold"
        )));
    }
    let mut out = format!(
        "//! Oracle suite `{suite}`, scaffolded from GDScript by `translate.scaffold`: every test\n\
         //! fails first. Translate the commented GDScript inside\n\
         //! `oracle({suite:?}, \"<label>\", |t| {{ .. }})` with the runner's assertions (`t.equal`,\n\
         //! `t.check`, ...), then make it pass. Run with `CONCORDIA_ORACLE_RESULTS=port/oracle/results`\n\
         //! so `translate.verify` sees the counts.\n\n\
         #[allow(unused_imports)]\n\
         use concordia_translate_harness::{{GodotRng, oracle}};\n"
    );
    let mut used = Vec::new();
    for group in &groups.groups {
        let name = names::unique_fn_name(&group.label, &mut used);
        let _ = write!(
            out,
            "\n#[doc = {:?}]\n#[test]\nfn {name}() {{\n",
            format!(" label: {}", group.label)
        );
        for line in groups.setup.iter().chain(&group.lines) {
            let _ = writeln!(out, "    // {}", line.trim_end());
        }
        let _ = writeln!(
            out,
            "    todo!({:?});\n}}",
            format!("port: {}", group.label)
        );
    }
    Ok(out)
}
