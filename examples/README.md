Small sample projects used by tests and docs.

- `m0-sandbox`, `m1-physics-stack`, `m2-lamplight`, `m2-scripting`: the M0–M2 samples.
- `m4-canyon`: the M4 gate's canyon (4.4c), about 22 M source triangles of generated rock. Its `.glb` files aren't in git; `gen.restore` (or `just canyon-build`) makes them from the sidecars' recipes.
- `m8-quarry`: the M8 gate's proving ground (8.11b): a 2,025-brick gate wall, a launcher fired by input through a graph, and the fixture mannequin walking in a generated cape and skirt. Its `.glb` files aren't in git; `gen.restore` (or `just quarry-build`) makes them.
- `m11-sparx`: the M11 gate's particle scenes (11.0/11.13): campfire, spark fountain, comet trail, shard burst, a million motes, a hall of 128 braziers, and a lit smoke column between glass panels in fog. `just sparx-build` writes them; generated textures and the shard mesh aren't in git.
- `m12-rig`: the M12 gate's rigging fixtures (12.0a): an original 22-bone mannequin with a walk, a four-legged strider over a stepped floor, a 12-segment reed, a four-joint crane and a crowd of 1,000 mannequins. `just rig-build` writes the characters (committed `.glb`, checked by `rig_fixtures_are_deterministic`) and the scenes.
