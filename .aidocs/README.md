# .aidocs

AID (Agent Interface Document) files for Concordia: token-efficient API and architecture docs for AI agents, queryable with `squire`/`cartograph`. Format and tools: https://github.com/dan-strohschein/AID-Docs.

- One `.aid` file per source directory: `concordia-render.aid` is `crates/concordia-render/src/`, `concordia-render.gi.photon.aid` is `src/gi/photon/`. `manifest.aid` indexes them.
- **Layer 1** (`@layer skeleton` in the manifest): mechanical, from `aid-gen-rust --internal`. Signatures, types, `@calls` across crates, source locations.
- **Slang shaders** (`@lang slang`, `@layer skeleton`, e.g. `concordia-render.shaders.aid`): Layer 1 from `aid-gen-slang --output /tmp/slang .`; run it first, then `aid-gen-rust --internal --shaders /tmp/slang --output /tmp/l1 .` so Rust `"x.slang", "entry"` calls link to the entry points.
- **Layer 2** (`@layer l2`): AI-written semantics on top of Layer 1 — workflows, invariants, error maps, locks, antipatterns — every claim linked to source with `[src: file:line]`. Done for core, render, rhi, scene, api, physics, assets, script, app, graph and ui.
- `.l1/` holds the Layer 1 snapshot each Layer 2 file was built on, for incremental updates.
- `FINDINGS.md`: likely bugs and doc drift the Layer 2 pass noticed (unverified leads).
- `L2-REFRESH.md`: Layer 2 modules whose claims went stale, the work list for the next Layer 2 pass.

## Updating

Don't run `squire generate` or `aid-gen-rust --output .aidocs` here: it overwrites the Layer 2 files with Layer 1. Instead:

```bash
aid-gen-rust --internal --output /tmp/l1 .                 # fresh Layer 1
cp /tmp/l1/<module>.aid .aidocs/<module>.aid               # Layer 1-only modules: just replace
# Layer 2 modules: build an incremental prompt for the changed entries
aid-gen-l2 generate --l1 /tmp/l1/<module>.aid --old-l1 .aidocs/.l1/<module>.aid \
  --existing-l2 .aidocs/<module>.aid --source .
aid-gen-l2 stale --aid .aidocs/<module>.aid --project-root .   # claims whose source changed
```

`@source_file` and `[src:]` paths are relative to the workspace root, so always pass `--source .` / `--project-root .` from there.
