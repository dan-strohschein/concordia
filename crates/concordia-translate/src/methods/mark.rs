//! `translate.mark`: change a unit's status or oracle suites, by an actor, as an undoable edit.

use concordia_api::{ApiError, CallCtx, Engine, Method};
use concordia_command::Actor;
use concordia_interchange::{ScriptBinding, UnitStatus};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::files::{invalid, read_unit, unit_path};
use super::verify::parity_problems;
use crate::unit::{TranslationUnit, UnitEvent, check_transition};

/// Change a translation unit's status (untranslated → scaffolded → translated → verified; going back needs a reason) or its linked oracle suites. Verified needs every linked suite green with at least the Godot baseline's assertions. Logged with the actor; undoable.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TranslateMark;

/// `translate.mark` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct TranslateMarkParams {
    /// The unit id (e.g. "scripts/door.gd").
    pub unit: String,
    /// The new status.
    pub status: Option<UnitStatus>,
    /// Why, when reopening (moving back).
    pub reason: Option<String>,
    /// The oracle suites that verify the unit (replaces the list).
    pub oracle_suites: Option<Vec<String>>,
    /// The component the translation became and its entity fields by node path (replaces the binding); import.run attaches it to every node with the script.
    pub binding: Option<ScriptBinding>,
    /// Who is changing it.
    pub actor: Option<Actor>,
}

/// `translate.mark` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TranslateMarkResult {
    /// The unit id.
    pub id: String,
    /// Its status now.
    pub status: UnitStatus,
    /// Its oracle suites now.
    pub oracle_suites: Vec<String>,
    /// Its binding now.
    pub binding: Option<ScriptBinding>,
    /// Status changes recorded.
    pub history: u32,
}

impl Method for TranslateMark {
    const NAME: &'static str = "translate.mark";
    const MUTATES: bool = true;
    type Params = TranslateMarkParams;
    type Result = TranslateMarkResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: TranslateMarkParams,
    ) -> Result<TranslateMarkResult, ApiError> {
        let actor = ctx.actor()?.to_string();
        if p.status.is_none() && p.oracle_suites.is_none() && p.binding.is_none() {
            return Err(invalid("give a status, oracle_suites or a binding").at("/status"));
        }
        let mut unit = read_unit(engine, &p.unit)?;
        if let Some(suites) = p.oracle_suites {
            unit.oracle_suites = checked_suites(suites)?;
        }
        if let Some(binding) = p.binding {
            unit.binding = Some(checked_binding(binding)?);
        }
        if let Some(to) = p.status {
            transition(engine, &mut unit, to, p.reason, actor)?;
        }
        let text = unit.to_ron().map_err(invalid)?;
        engine.write_text(ctx, Self::NAME, &unit_path(&unit.id)?, ".unit.ron", &text)?;
        Ok(TranslateMarkResult {
            id: unit.id.clone(),
            status: unit.status,
            oracle_suites: unit.oracle_suites.clone(),
            binding: unit.binding.clone(),
            history: u32::try_from(unit.history.len()).unwrap_or(u32::MAX),
        })
    }
}

/// Suite names: non-empty, no path separators, no duplicates.
fn checked_suites(suites: Vec<String>) -> Result<Vec<String>, ApiError> {
    for (i, s) in suites.iter().enumerate() {
        let bad = s.trim().is_empty() || s.contains(['/', '\\']) || s.starts_with('.');
        if bad || suites[..i].contains(s) {
            return Err(
                invalid(format!("oracle suite {s:?} is empty, a path or repeated"))
                    .at(format!("/oracle_suites/{i}")),
            );
        }
    }
    Ok(suites)
}

/// A binding names a module component (`<module>.<Type>`) and non-empty fields and node paths.
fn checked_binding(binding: ScriptBinding) -> Result<ScriptBinding, ApiError> {
    check_binding(&binding).map_err(|e| invalid(e).at("/binding"))?;
    Ok(binding)
}

/// Why `binding` can't be used, if it can't.
pub(crate) fn check_binding(binding: &ScriptBinding) -> Result<(), String> {
    let c = binding.component.as_str();
    let module_type = c
        .split_once('.')
        .is_some_and(|(m, t)| !m.is_empty() && !t.is_empty());
    if !module_type {
        return Err(format!(
            "binding component {c:?} must be a module type, `<module>.<Type>`"
        ));
    }
    if let Some((f, p)) = binding
        .nodes
        .iter()
        .find(|(f, p)| f.trim().is_empty() || p.trim().is_empty())
    {
        return Err(format!(
            "binding node {f:?} → {p:?}: fields and node paths can't be empty"
        ));
    }
    match binding.with.keys().find(|k| k.trim().is_empty()) {
        Some(k) => Err(format!("binding with {k:?}: a component needs a name")),
        None => Ok(()),
    }
}

/// Moves `unit` to `to` (verified only at parity) and records it.
fn transition(
    engine: &Engine,
    unit: &mut TranslationUnit,
    to: UnitStatus,
    reason: Option<String>,
    actor: String,
) -> Result<(), ApiError> {
    check_transition(unit.status, to, reason.as_deref()).map_err(|e| invalid(e).at("/status"))?;
    if to == UnitStatus::Verified {
        let problems = parity_problems(engine, unit)?;
        if !problems.is_empty() {
            return Err(invalid(format!(
                "{} can't be verified: {}",
                unit.id,
                problems.join("; ")
            ))
            .at("/status"));
        }
    }
    unit.history.push(UnitEvent {
        from: unit.status,
        to,
        actor,
        reason,
    });
    unit.status = to;
    Ok(())
}
