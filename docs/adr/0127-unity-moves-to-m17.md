# ADR-0127: Unity import moves to M17
- Status: Accepted (the author's ruling at M5's refinement, 2026-12-03)
- Date: 2026-12-03
- Amends: `docs/design.md` (M5's gate), ADR-0048

## Context
M5 as written covered Godot, Unity and Unreal (about 19 weeks). Unity fixtures need the Unity editor on the author's Mac, and `design.md` makes the first Godot level the gate-critical item.

## Decision
M5 delivers interchange v1, the Godot port and the Unreal path. The Unity importer, the Unity editor package, C# translation, Unity licence evidence and the experimental `.uasset` reader move to **M17: Unity import**. Interchange v1 keeps its Unity-facing variants, so M17 builds on it without a schema break.

## Consequences
M5's gate drops the Unity items and gains the Godot ones. `design.md` is updated to match.
