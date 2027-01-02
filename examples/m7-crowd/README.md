# M7 crowd

A 490 m square where 100,000 people stroll: M7's gate (`tests/gates/m7_crowd.rs`) and its performance scene (`tests/perf/scenes/m7-crowd.perf.ron`). Our own work (CC0-1.0).

- `scenes/square.scene.ron`: the square alone. The gate's agent fills it over MCP.
- `scenes/crowd.scene.ron`: the square with a spawner of 100,000 `walker`s. `scenes/crowd_10k.scene.ron`: 10,000 on a 160 m square (`tests/perf/scenes/m7-crowd-10k.perf.ron`).
- `templates/walker.template.ron`: a crowd agent with simulation LOD, a cheaper mesh far away, and a `CrowdMind`: 100 neighbours share one mind.
- `templates/mind.template.ron` and `ai/stroll.bt.ron`: that mind, a behavior tree that picks somewhere near home and goes there. 1,000 of them think for everyone.
- `scenes/strollers.scene.ron`: the animated crowd. 5,000 people on a 120 m square, ten to a mind, of five kinds (`templates/stroller_<n>.template.ron`). Within 25 m of the camera each is a skinned 22-bone mannequin (2,412 triangles, from `m12-rig`) playing its own `anim/stroll_<n>.animgraph.ron`, which `MoveSpeed` blends from standing to walking; beyond, a 40-triangle figure. Its performance scene is `tests/perf/scenes/m7-strollers.perf.ron`.
- `ai/stroller.profile.ron`: what the minds are given. A profile gives an actor its home; without one, nobody walks.

`just crowd-build` writes the scenes, materials and mesh sidecars anew.
