# unreal-sample-port

BP_Door from the synthetic Unreal bundle (`tests/fixtures/unreal/sample.ixbundle`), translated to a gameplay graph through the `translate.*` tools (M5 5.12). See `docs/guides/porting-from-unreal.md`.

- `graphs/BP_Door.graph.ron`: `translate.scaffold`'s skeleton with its two placeholders replaced (the timeline as `Playing`, `Time` and `Dt` variables advanced on `event.on_tick`; the `DoorMesh` reference as the graph's own entity).
- `scenes/door.scene.ron`: the door's mesh in engine space, with the trigger's box moved onto it (a compiled graph reaches only its own entity), and a sphere moving through as the trace's mover does.
- `port/oracle/`: the trace (synthetic until the PIE trace is recorded), its bindings, and what `translate.oracle` made of them; `port/units/`: the unit, verified by the playtest.

`cargo nextest run -p concordia-tests --test integration -E 'test(/^unreal_port::/)'` checks it.
