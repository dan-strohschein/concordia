# ADR-0541: The forward fragment shader reads only the push words every route shares
- Status: Proposed (M21 21.106, 2026-12-23)
- Date: 2026-12-23

## Context
The canyon (`examples/m4-canyon`) drew only its sky on the Mac: ground and rocks were black. On Linux the same scene went dark under the own TAAU, frame after frame (the lower quarter's mean green fell from 156 to 63 in six frames at 640 × 360), and `canyon_taau_runs_at_1440p` sat just under its floor (19.78 against 20). That was taken for an exposure change, but the camera is manual and the lighting was unchanged.

The forward fragment shader `fs` serves several vertex routes. The M1 route pushes `DrawPush` (19 words). The meshlet routes push `MeshletPush` (9 words: `meshlet_vs`, the compute and indirect paths) or `TaskPush` (15 words: the mesh-shader path). Their first five words line up with `DrawPush`, so `fs` used to read only `frame`, `instances`, `materials` and `material`. In 21.50 (#551) the translucent depth pre-pass added `DrawPush.prepass`, and `shade_pixel` started to read `push.prepass` (word 18 since 21.56). On a meshlet route that word is past the pushed block, so its value is undefined:
- On Vulkan it holds whatever an earlier push left in the command buffer. Without temporal work it stayed zero. With the TAAU the resolve's 80-byte push came before the next frame's draws, its word 18 was non-zero, and every meshlet surface returned the pre-pass's `float4(0)`. The history then faded toward black.
- On Metal the bytes past `setBytes`' length are garbage on every draw. So every meshlet surface was black in every view, the `uv1` view included (the generated rock in `m15_uv1_view`; the Fox is skinned and takes the M1 route).

## Decision
1. Only the vertex stage reads the pre-pass flag. `vs`, the M1 route that draws a pre-pass, writes `VsOut.pass = PASS_DEPTH_PREPASS` (3) when `push.prepass` is set. `shade_pixel` tests `i.pass` instead of the push. The meshlet routes write `pass` 0, 1 or 2 as before, so they can never be taken for a pre-pass.
2. Rule: a fragment stage shared by the M1 and meshlet routes reads no push word after `material`. Anything else per draw reaches it through `VsOut` or the material rows. `DrawPush`, `MeshletPush` and `TaskPush` say so in their doc comments.

`VsOut` does not grow: `pass` already exists, which keeps Metal's 128 mesh vertices within 32 KiB (ADR-0537).

## Consequences
- The canyon is lit again on every route and stays lit under the TAAU: `canyon_ground_stays_lit_under_taau` checks eight frames. The canyon goldens predate the bug, so the frames should match them again without a re-bless.
- The `occlusion` view never sees pass 3: a pre-pass draw returns before the view modes.
- No interchange or schema change.
