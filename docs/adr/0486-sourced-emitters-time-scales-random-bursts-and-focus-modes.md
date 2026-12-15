# ADR-0486: Emitters spawning at another emitter's particles, emitter time scales, random burst counts and widget focus modes
- Status: Proposed (M21 21.51, 2026-12-15)
- Date: 2026-12-15
- Builds on: ADR-0240, ADR-0241 and ADR-0242 (Sparx's effect model, GPU passes and runtime), ADR-0386 (GPU and CPU reference parity), ADR-0482 (Sparx Niagara parity), ADR-0484 (script focus and `UiNavigation`)

## Context
Four shortfalls led the reference port's import report.

1. **Trail emitters were dropped.** The port's Niagara-style addon has emitters that spawn at another emitter's particles through location events, drawn as ribbon trails, and Sparx had no way to express them. Niagara does this with event handlers (Location, Death and Collision events; "Spawn Particles from Other Emitter") and draws trails with its Ribbon renderer.
2. **Emitters played at normal speed.** The addon's and Godot's `speed_scale` had no target. Niagara has time dilation.
3. **Bursts had a fixed count.** A random count was imported as the middle of its range. Niagara's Spawn Burst Instantaneous draws a count from a range.
4. **Every interactive widget took focus (gap 64).** Godot's `focus_mode` and Unreal's `UWidget::SetIsFocusable(false)` let a widget refuse focus, so clicks don't steal it and Tab passes it by.

## Decision
1. **`SpawnRule::FromParticles { emitter, count }`.** An emitter with this rule spawns `count` particles per step at each live particle of a source emitter in the same effect, in the source's alive-list order. Each new particle's spawn position is offset from its source particle's position, turned by the instance transform in `World`. Its `ribbon_id` starts as the source particle's `Id`, so a Ribbon renderer draws one trail per source particle. Validation requires the rule to be the emitter's only rule, the source to exist and be another emitter, the two to share a simulation space, and the source to have no source itself (no chains).
   - **GPU.** The step record grows from 12 to 20 words (`SPARX_RECORD_SOURCE_*`). It carries the source slice's counters, its current alive list and its attributes as bindless indices, plus the slice, its capacity, and the byte addresses of its `position` and `Id` regions. `sparx_setup` adds `each × the source's alive count` to the request. A sourced emitter's Spawn kernel uses its own entry point: it reads the `j / each`th source particle for its first `each × alive` spawns, and its glue takes the source position and id. Other emitters keep the plain entry. Template version 7.
   - **Ordering.** `SparxSim::frame` records every unsourced definition first, then sourced ones, which read their source after the source's whole frame. `SimInstance.source` names the source instance's key, which `effects` derives from the same entity and generation.
   - **CPU reference.** `ReferenceSim` steps sources before sourced emitters each step and mirrors the glue. The two agree exactly when a frame is one step. With several steps per frame, a trail reads its source's state at the end of the frame (an open item).
2. **`Emitter.time_scale`.** Each step simulates `dt × time_scale` of the emitter's own time: its spawn windows, delay, duration, ages and motion. The GPU recorder scales the step before building the record, and the reference scales the step per emitter. `effect_duration` converts each emitter's end back to instance time, and a sourced emitter ends after its source's last particle.
3. **`SpawnRule::Burst { most }`.** A burst with `most` set draws each firing's count from `count..=most`. The draw is `sparx_argument_random` keyed by the instance seed, the rule and the firing's index (in the particle id slot, module `RATE_DRAW − 1`; argument draws leave the tick out). This happens in the shared `sim::spawn_count`, so the GPU and the reference cannot differ. A step draws at most 1024 firings and gives any beyond that the range's middle.
4. **`UiFocus.mode: FocusMode { All, Click, None }`.** `focus::focusable` (clicks and `UiFocusRequest`) refuses `None`. `focus::navigable` (Tab order, arrows and `UiNavigation`) also requires `All`. Scripts change the mode by writing `UiFocus`.
5. **Interchange 1.40.** It adds `IxSpawn::FromEmitter`, `IxSpawn::Burst.most`, `IxParticles.time_scale` and `.trail` (`IxTrail`: segments and an optional axis; lowered to a Ribbon renderer), and `IxUiElement.focus` (`IxUiFocusMode`). Lowering resolves a source by its emitter name to its Sparx key and puts the sourced emitter in the source's space. The importers map the addon's `spawn_from_location_events`, `ribbon_renderer` (`trail_lifetime`, `width_curve`, `sections`), `speed_scale` and random burst counts, plus Godot's particle `speed_scale` and `Control.focus_mode`.

## Consequences
- The import report's trail, location-event, speed and random-count shortfalls close. The addon's `follow_emitter` and `sub_emitter_event` (death or collision events) remain reported, as do Godot's `GPUParticles3D.sub_emitter` nodes (another node's particles, not an emitter of the same effect).
- Every kernel changes (template v7), so the first run after the update recompiles them. A record is 80 bytes per slice and step.
- Trail capacity is the importer's estimate: the source's capacity × `count` × the steps in a point's lifetime at 60 Hz. Spawns beyond capacity are dropped and counted, as always.

## References
Public documentation only.
- Epic Games, Unreal Engine documentation: Niagara Event Handlers (Location, Death and Collision events, "Spawn Particles from Other Emitter"), the Particle Attribute Reader data interface, the Ribbon Renderer, Spawn Burst Instantaneous (Spawn Count), and system and emitter time dilation; UMG `UWidget::SetIsFocusable` and `IsFocusable`.
- Godot Engine documentation (class reference): `GPUParticles3D.speed_scale` and `sub_emitter`, `CPUParticles3D.speed_scale`, `Control.focus_mode` (`FOCUS_NONE`, `FOCUS_CLICK`, `FOCUS_ALL`).
