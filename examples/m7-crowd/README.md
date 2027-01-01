# M7 crowd

A 490 m square where 100,000 people stroll: M7's gate (`tests/gates/m7_crowd.rs`) and its performance scene (`tests/perf/scenes/m7-crowd.perf.ron`). Our own work (CC0-1.0).

- `scenes/square.scene.ron`: the square alone. The gate's agent fills it over MCP.
- `scenes/crowd.scene.ron`: the square with a spawner of 100,000 `walker`s.
- `templates/walker.template.ron`: a crowd agent with simulation LOD, a cheaper mesh far away, and a `CrowdMind`: 100 neighbours share one mind.
- `templates/mind.template.ron` and `ai/stroll.bt.ron`: that mind, a behavior tree that picks somewhere near home and goes there. 1,000 of them think for everyone.

`just crowd-build` writes the scenes, materials and mesh sidecars anew.
