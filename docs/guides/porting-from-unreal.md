# Porting an Unreal game's Blueprints

Concordia imports an Unreal bundle's levels, meshes, materials and physics (`concordia import unreal <bundle>`, written by the exporter plugin in `tools/unreal-exporter`), and gives each Blueprint a **translation unit** (language `Blueprint`). A Blueprint becomes a gameplay graph (`.graph.ron`, see `graphs.md`), not Rust. The engine transliterates what it can and leaves the rest to your agent; it never calls an LLM, and nothing here needs an API key. The units, oracle and `translate.*` loop are the ones in `porting-from-godot.md`. Exporting and importing the bundle itself is in `importing-from-unreal.md`.

## The pieces
- **The Blueprint model** (`translate_inspect` on `blueprints/<name>.json`): the components (parents first), member variables with defaults, the events each graph handles, function and macro graphs, timelines, and every node keyed by its member reference (`KismetMathLibrary::Lerp`, or the node class, `K2Node_Timeline`).
- **The K2 map** (`crates/concordia-translate/maps/unreal-k2.map.ron`, `translate_map {"k2": "…"}`): each Blueprint node's graph node, its pin mapping (with scales for units and handedness), its semantics from Unreal's Blueprint API reference, a coordinate note, and a confidence (`Exact`, `Approximate`, `Unmapped`). Every graph node it names is checked against the engine's graph library.
- **The skeleton** (`translate_scaffold`): one `.graph.ron` per Blueprint graph. Mapped nodes are transliterated with their links and defaults; every other node becomes a `translate.placeholder` holding the node's original JSON, which fails checking (`placeholder`) until replaced. `placeholders` lists what's left; `review` lists the `Approximate` nodes to check, and pin values the map had no place for.

## Space
Unreal is centimetres, Z up, left-handed, X forward; the engine is metres, Y up, right-handed, −Z forward. Imported scenes are converted already; values written in a Blueprint are not. A location (x, y, z) is engine (y, z, −x) × 0.01. A yaw θ (about Z) is −θ about the engine's +Y, so `MakeRotator`'s Yaw is scaled by −π/180 into `quat.from_euler`.

## What doesn't transliterate
- **Timelines.** Keep `Playing` and `Time` variables; the event that plays the timeline sets `Playing`; on `event.on_tick`, gated by `Playing`, `Time = min(Time + dt, length)`, then evaluate the track. Two cubic keys with flat tangents are s²(3 − 2s).
- **Component references.** After import each component is its own entity, and a compiled graph reaches only its own entity: run the graph on the component's entity (and move a trigger's collider there if the event needs it).
- **BeginPlay, Delay, PrintString, DestroyActor**: see their map entries.

## Verifying
A Blueprint unit has no test suites: link playtests and verify through them. The exporter's PIE recorder writes a trace in the Godot trace's JSON (with an `"unreal"` key); its bindings say `space: Unreal`, with `rotation: true` on quaternion keys (asserted per component; q and −q both pass). `translate_oracle` converts it; `translate_mark {"unit": …, "playtests": [ … ]}` links it; `Verified` needs each linked playtest to pass. The worked example is `examples/unreal-sample-port` (BP_Door).
