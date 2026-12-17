# ADR-0498: Excluded translation units, and the import report reading unit progress
- Status: Proposed (M21 21.63, 2026-12-17)
- Date: 2026-12-17
- Builds on: ADR-0123 (translation units), ADR-0122 (the import report)

## Context
The import report's NeedsAgent count is meant to show the translation work left. It didn't. Every script got two NeedsAgent entries whatever its unit file said: "carried by the interchange but lowered by translate", and "is a translation unit; translate it". A port that had translated, verified or deliberately dropped most of its scripts still reported them all as agent work. There was also no status for a script that is deliberately not ported, such as an editor-only tool or code an engine feature replaces.

## Decision
1. **`UnitStatus::Excluded`** marks a unit that is deliberately not ported. `TranslationUnit.reason` (optional; older files still read) says why.
   - An `Excluded` unit must have a non-empty reason, and only an `Excluded` unit may have one. `TranslationUnit::read` checks this when it loads a unit (`TranslationUnit::check`).
   - `check_transition`: moving to `Excluded` needs the reason, from any status. Leaving `Excluded` needs a reason, as reopening does. `Excluded` sits outside the `untranslated → verified` order.
   - `translate.mark` stores the trimmed reason on the unit when it excludes it, and clears the reason when the unit leaves `Excluded`. `translate.mark` and `translate.list` return the reason.
   - In `translate.list`, an excluded dependency counts as settled for `ready`, as a verified one does. The port gate's unit check accepts an excluded unit, as it accepts a verified one.
2. **The import reads each unit's progress.** `UnitWriter::progress(text)` returns a `UnitProgress` (status and reason). It returns `None` by default, and `None` for a file it can't read. The import's `read_units` reads each existing unit file once, for its binding and its progress, and passes the progress to lowering in `LowerOptions.progress`.
3. **Both script entries map by progress** (`UnitProgress::outcome`):
   - `Translated` or `Verified` becomes `Info`, "translated (unit status X)".
   - `Excluded` becomes `Dropped`, with the reason.
   - `Untranslated`, `Scaffolded`, and a missing or unreadable unit file stay `NeedsAgent`, as before. The import never fails over a unit's progress.
   - A bound script whose component isn't registered is still `NeedsAgent`, whatever its status.

## Consequences
- The report's NeedsAgent count falls as units are translated or excluded, so it measures the port's progress.
- The interchange version goes to 1.48 for the new `UnitStatus` variant, which the schema and the editor types carry.
- An excluded unit keeps its file and history, so a later decision can reinstate it.
