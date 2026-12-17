//! `translate.mark`: change a unit's status, oracle suites or playtests, by an actor, as an
//! undoable edit.

use concordia_api::{ApiError, CallCtx, Engine, Method};
use concordia_command::Actor;
use concordia_interchange::{ScriptBinding, UnitStatus};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::files::{invalid, read_unit, unit_path};
use super::verify::parity_problems;
use crate::unit::{TranslationUnit, UnitEvent, check_note, check_transition};

/// Change a translation unit's status (untranslated → scaffolded → translated → verified; going back needs a reason; excluded, a unit deliberately not ported, needs the reason and so does leaving it), its note (why it stops short of the next status; a status change clears it unless a new one is given; "" clears it), its linked oracle suites or its linked playtests. Verified needs every linked suite green with at least the Godot baseline's assertions and every linked playtest passing (assert.eval). Logged with the actor; undoable.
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
    /// Why, when reopening (moving back), excluding or un-excluding.
    pub reason: Option<String>,
    /// The oracle suites that verify the unit (replaces the list).
    pub oracle_suites: Option<Vec<String>>,
    /// The component the translation became and its entity fields by node path (replaces the binding); import.run attaches it to every node with the script.
    pub binding: Option<ScriptBinding>,
    /// The playtests that verify the unit (project-relative `.playtest.ron`; replaces the list).
    pub playtests: Option<Vec<String>>,
    /// Why the unit stops short of its next status (e.g. an engine gap); "" clears it.
    pub note: Option<String>,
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
    /// Its playtests now.
    pub playtests: Vec<String>,
    /// Status changes recorded.
    pub history: u32,
    /// Its note now.
    pub note: Option<String>,
    /// Why it is excluded, if it is.
    pub reason: Option<String>,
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
        if p.status.is_none()
            && p.oracle_suites.is_none()
            && p.binding.is_none()
            && p.playtests.is_none()
            && p.note.is_none()
        {
            return Err(
                invalid("give a status, a note, oracle_suites, playtests or a binding")
                    .at("/status"),
            );
        }
        let mut unit = read_unit(engine, &p.unit)?;
        if let Some(suites) = p.oracle_suites {
            unit.oracle_suites = checked_suites(suites)?;
        }
        if let Some(binding) = p.binding {
            unit.binding = Some(checked_binding(binding)?);
        }
        if let Some(playtests) = p.playtests {
            unit.playtests = checked_playtests(playtests)?;
        }
        if let Some(to) = p.status {
            transition(engine, ctx, &mut unit, to, p.reason, actor)?;
            unit.note = None;
        }
        if let Some(note) = p.note {
            check_note(unit.status, &note).map_err(|e| invalid(e).at("/note"))?;
            unit.note = Some(note.trim().to_owned()).filter(|n| !n.is_empty());
        }
        let text = unit.to_ron().map_err(invalid)?;
        engine.write_text(ctx, Self::NAME, &unit_path(&unit.id)?, ".unit.ron", &text)?;
        Ok(TranslateMarkResult {
            id: unit.id.clone(),
            status: unit.status,
            oracle_suites: unit.oracle_suites.clone(),
            binding: unit.binding.clone(),
            playtests: unit.playtests.clone(),
            history: u32::try_from(unit.history.len()).unwrap_or(u32::MAX),
            note: unit.note.clone(),
            reason: unit.reason.clone(),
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

/// Playtest paths: project-relative `.playtest.ron` documents, no duplicates.
fn checked_playtests(playtests: Vec<String>) -> Result<Vec<String>, ApiError> {
    for (i, p) in playtests.iter().enumerate() {
        let at = format!("/playtests/{i}");
        concordia_command::check_document_path(p).map_err(|e| invalid(e).at(at.clone()))?;
        if !p.ends_with(".playtest.ron") || playtests[..i].contains(p) {
            return Err(
                invalid(format!("playtest {p:?} is not a .playtest.ron or repeated")).at(at),
            );
        }
    }
    Ok(playtests)
}

/// Moves `unit` to `to` (verified only at parity) and records it.
fn transition(
    engine: &mut Engine,
    ctx: &CallCtx,
    unit: &mut TranslationUnit,
    to: UnitStatus,
    reason: Option<String>,
    actor: String,
) -> Result<(), ApiError> {
    check_transition(unit.status, to, reason.as_deref()).map_err(|e| invalid(e).at("/status"))?;
    if to == UnitStatus::Verified {
        let problems = parity_problems(engine, ctx, unit)?;
        if !problems.is_empty() {
            return Err(invalid(format!(
                "{} can't be verified: {}",
                unit.id,
                problems.join("; ")
            ))
            .at("/status"));
        }
    }
    unit.reason = reason
        .as_deref()
        .map(str::trim)
        .filter(|_| to == UnitStatus::Excluded)
        .map(str::to_owned);
    unit.history.push(UnitEvent {
        from: unit.status,
        to,
        actor,
        reason,
    });
    unit.status = to;
    Ok(())
}
