# ADR-0443: Property tracks
- Status: Accepted (M21 gate 21.23, 2026-12-12; proposed M21 21.0, 2026-12-09)
- Date: 2026-12-09
- Builds on: ADR-0421 (clip format additions), the shared Hermite curves, `PropertyTween`, `concordia-reflect`; coordinated with M25a's cinematics (ADR-0520, Proposed)

## Context
Clips key bones and rig controls only. Games also animate visibility, material colours, emitters and plain node transforms; Godot does it with value and transform tracks, Unreal with Timelines, curve assets and Sequencer property tracks. M25a plans a reflected-property evaluator for cinematics.

## Decision
1. **One evaluator.** `concordia-anim` gets a single evaluator that samples a curve (the shared Hermite curves) or stepped keys, and writes a reflected component field through `concordia-reflect`. M25a's property track reuses it; there are never two.
2. **Clips gain property tracks.** A defaulted section in `.clip.ron` (an amendment to ADR-0421): a target (a relative entity path plus a component and field), keys, and interpolation. It is left out of the text when empty.
3. **Import.** Godot's value tracks, and its position and rotation tracks on non-bone nodes, map onto property tracks.

## Consequences
- One code path animates fields for clips, cinematics and tweens.
- The Sequence editor's UI for property tracks is a later step.
