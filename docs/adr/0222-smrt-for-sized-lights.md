# ADR-0222: Shadow-map ray tracing for sized lights
- Status: Accepted (M10 10.4, 2026-12-01; S6 and Q2 of the M10 refinement, approved by the author 2026-12-01)
- Date: 2026-12-01
- Builds on: ADR-0091 (shadows; its 4.7d amendment: PCSS over the VSM), ADR-0090 (quality against the path tracer), ADR-0220 (M10's scope)

## Context
M4 4.7d gave point, spot and directional lights a size and softened their shadows with percentage-closer soft shadows (PCSS) over the virtual shadow maps. PCSS estimates the penumbra from the blockers' average depth, so for 0.4 m lights near short occluders (the spell arena's rubble) its shadows stay firm where the path tracer's nearly vanish: against the soft references PCSS scored the same as hard lights (`later-backlog.md`, now M10 10.4). M9 wanted shadow-map ray tracing (SMRT) too.

## Decision
1. **SMRT for sized local lights, behind a setting.** `[render.vsm] soft_shadows = "pcss" | "smrt"` (default `pcss`), `smrt_rays` (8, 1..=16) and `smrt_steps` (8, 1..=32); `render.set_shadows` takes `soft_shadows` for a session and perf scenes may set it. The setting reaches the shader as `VsmParams.soft.w` (0 for PCSS; rays and steps otherwise), so the setting leaves PCSS's path alone.
2. **The technique** (written from Epic's public virtual shadow map talks and documentation; no Unreal source): per pixel and light, rays from the receiver (offset by the PCF path's biases) toward points on the light's disc (a Vogel disc rotated per pixel by interleaved gradient noise). Each ray is sampled from 60 % of the way to the light back to the receiver, at t = 0.6·u² (denser near the receiver), through the stored depth of the receiver's mip. A sample in front of the stored depth records that surface and its slope per step (clamped to twice the ray's own step); a sample behind it blocks the ray only when it is also behind that surface extrapolated, so a ray passing behind an occluder's silhouette goes on (the penumbra) while one crossing a surface stops (the umbra). A first sample already behind the stored depth blocks (an occluder near the light). The light reaching the pixel is the fraction of rays that get through.
3. **The sun keeps PCSS** under either setting: its soft shadows already beat hard ones by the courtyard's margin (4.7d), and no case needs SMRT there yet.
4. **PCSS for local lights fixed** (found by 10.3, 2026-12-01): 4.7d's shader passed `(dist, texel, radius, range)` to `vsm_local_soft`, an HLSL/Slang comma expression that splats the range into every term, so the light's radius never reached the search or the penumbra. It is now a `float4`. With the radius in play the wide kernel shadowed the floor itself (page-shaped patches around each light), so every tap's comparison also allows for the receiver's slope over its distance (`vsm_local_blocks`). Local PCSS images change; the sun's PCSS and zero-size lights are unchanged.
5. **PCSS stays the default and the low tier** (Q2). SMRT becomes the default only if 10.4's quality measurements show it matching the path tracer better and the lead's cost run (`smrt_vs_pcss_cost_report`, perf alone) finds the cost acceptable.
   **Measured (M10 10.9, 2026-12-02; release, alone, RTX 3090, Vulkan): SMRT stays opt-in.** On the rubble perf scene SMRT's frame is 1.67× PCSS's (10.09 ms median against about 6.05 ms) and its forward pass 2.61× (+4.2 ms), for a quality gain inside the noise: FLIP against the path tracer 0.0051 / 0.0065 (iso / ground) against PCSS's 0.0054 / 0.0067, and against the analytic penumbra SMRT's error is the larger (0.101 against 0.094). PCSS is the default and the low tier; `soft_shadows = "smrt"` is the high tier's opt-in.

## Consequences
- Quality on the rubble case is in M10's plan, 10.4 As built (FLIP of PCSS, SMRT and hard lights against the path tracer), and the bar `smrt_over_hard` in `tests/golden/m4_reference/m10_smrt_gaps.ron`.
- Samples stay within the 64 texels marked around a sized light's pixels (`VSM_SOFT_MAX_TEXELS`), so no marking changes; occluders in the last 40 % toward the light are seen only through the first sample's stored depth.
- One depth layer can't tell an occluder's thickness: extrapolation guesses it, so thin casters seen edge-on may leak and thick ones may over-block at grazing angles. Each ray is binary: with 8 rays the penumbra is dithered per pixel (temporal accumulation smooths it under TAA).

## Alternatives considered
- **Tuning PCSS** (several blocker clusters, a wider search at a coarser mip): keeps the average-blocker estimate that fails on short occluders.
- **Hardware ray-traced shadows:** exact, but needs ray tracing and the scene's acceleration structures on every light; SMRT runs wherever VSM does.
- **A fixed occluder thickness** instead of extrapolation: one number can't fit both rubble and pillars.
