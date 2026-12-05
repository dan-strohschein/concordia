# ADR-0344: Motion blur
- Status: Accepted (M16 gate, 2026-12-05; written in step 16.5, approved by the author 2026-12-04)
- Date: 2026-12-04
- Builds on and amends: ADR-0018 (M16's stack order); M4's motion vectors (4.3b2) and temporal resolve (4.6)

## Context
Motion vectors exist (`Rg16Float`, internal size, UV units, now − then, unjittered; camera, objects and skinning). Particles and the grid write zero motion. ADR-0018 grouped motion blur with bloom and DoF without fixing its place against the resolve. Bloom (16.1) reads one named input, `post_input`, the HDR the tonemap reads.

## Decision
1. **Method:** McGuire, Hennessy, Bukowski and Osman, *A Reconstruction Filter for Plausible Motion Blur* (I3D 2012). A pixel's blur is a radius vector, its motion in output pixels times half the shutter. `post.motion_blur_tiles` keeps each 20-pixel tile's longest vector; `post.motion_blur_neighbours` the longest within `reach` tiles (`ceil(max radius / 20)`, at least 1, so any allowed radius is covered), clamped to the longest radius; `post.motion_blur_gather` takes the pixel and 7 taps on each side along that vector, stratified out to its tip (tap k of a side in ((k − 1)/7, k/7] of the radius) and jittered per pixel (an integer hash, fixed in time, so the CPU reference `motion_blur::reconstruct` computes the same bits), weighted by McGuire's three cases (a tap in front blurring over the pixel, the pixel blurring over a tap behind, both blurring alike) with a soft depth compare (5% of the nearer depth). The cone weights measure distance to the near edge of the tap's pixel (`1 − (d − ½)/r`), so a smear spans its whole length; a still pixel's half-pixel radius still covers no neighbour.
2. **Where:** after the temporal resolve and before bloom, at the output size, reading the internal-size motion and depth. Its output becomes `post_input`, so bloom blooms the blurred image. With temporal off it reads the forward pass's depth, kept sampleable by the same mechanism DoF uses (16.4's `sample_depth`: stored with one sample, min-resolved with MSAA).
3. **Settings:** `motion_blur: MotionBlur { amount, max, target_fps }` on `Camera`, reflected, `#[serde(default)]`, validated each frame with errors naming the field. `amount` is the shutter as a fraction of the frame (Unreal's Amount; 0.5 = 180°); `max` the longest blur as a fraction of the screen width (Unreal's Max, a whole smear, not a radius); `target_fps` makes the shutter relative to a target frame rate (Unreal's Target FPS; none = the real one).
4. **Off and still are bit for bit:** `amount` 0 (the default) or `max` 0 adds no pass. With it on, a pixel whose neighbourhood moves under half a pixel is copied unchanged, so a still frame is bit for bit the frame without motion blur.
5. **Lit view only:** debug views show their data as is.
6. **Particles are not blurred** (they write zero motion): by design. Particle motion vectors go to the backlog.

## Consequences
- A still frame, and motion blur off, are bit for bit (tested).
- Three small compute passes; the tile textures are RGBA32F (one texel per 20 × 20 pixels) and the output one HDR target at the output size. Timed as `post.motion_blur_*`, reported against M4's 0.8 ms `post` line, not asserted.
- With temporal off, motion blur on stores the forward pass's depth (one sample) or min-resolves it (MSAA): bandwidth only while it is on.
- `target_fps` needs the real frame interval; until a frame clock reaches the renderer (16.2's adaptation step), the shutter assumes 1/60 s, so `target_fps` is exact only at 60 fps. With `target_fps` none (the default) the shutter is exact at any rate, since motion vectors already span the real frame.
- Godot has no built-in motion blur: the importer maps nothing (16.7c records it).
- Unreal's Per Object Size (a minimum object size for blur) is not mapped.

## Alternatives considered
- **Before the resolve:** TAA's history would smear the blur again and the jitter would show in it.
- **After bloom:** blur and bloom would disagree on bright moving edges.
- **A fixed 3 × 3 neighbour max (McGuire 2012 as published):** caps the radius at one tile (20 px), well under Unreal's default Max at 1080p (5% = 96 px); the reach keeps the tile size and covers any allowed radius.
- **McGuire's published tap placement and pixel-centre distances:** measured 2 pixels short per smear on every length (6 for 8, 14 for 16): the taps stop short of the vector's tip and the cone reaches zero half a pixel early on each side.
- **Random jitter per frame:** smoother on average but noisy frame to frame; a fixed per-pixel pattern keeps still parts of the frame untouched and the strafe flicker low.
