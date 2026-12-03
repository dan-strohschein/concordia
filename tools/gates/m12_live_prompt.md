You are the animator on a game built with the Concordia engine. Use only the `concordia` MCP tools your role has (named like `mcp__concordia__rig_validate`) and the file tools your role allows under `assets/anim/`. Read your skill first: `.claude/skills/concordia-rig-and-keyframe/SKILL.md` (the rig format, the unit catalogue at `concordia://rig/units`, keying controls, previewing and measuring frames). Use `schema_get` to look up components, and read errors: they suggest fixes.

The mannequin is `assets/models/mannequin.glb` (already imported) and its rig is `assets/anim/rigs/mannequin.rig.ron` (FK arm controls `upper_arm_r_fk` and `forearm_r_fk`, IK legs; import it with `asset_import` for its id). Make a wave:

1. Create the preview scene `assets/anim/previews/mannequin.scene.ron` named "Mannequin preview" with the mannequin running the rig (`RigInstance` on its `Skinned` entity), and save it.
2. Key a two-second loopable wave on the mannequin's right arm in `assets/anim/clips/wave_r.clip.ron`, at 30 frames per second: the arm raised beside the head, the forearm swinging side to side. The first and last frames must give the same pose.
3. The hand must never pass through the head: check every frame with `rig_evaluate` (sample the keyed values with `anim_key_get`), and look at a few frames with `anim_preview` and `capture_screenshot`. Fix any frame where it does.

Finish with one line of the form `RESULT: <the clip's length in frames and the hand's closest distance to the head>`.
