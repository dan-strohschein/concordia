Vendored permissively licensed C/C++ (and one Rust) sources, each with its LICENSE file and a VENDOR.md recording the upstream, version and what was copied.

| Directory | Upstream | Version | License |
|---|---|---|---|
| `JoltPhysics/` | jrouwe/JoltPhysics | v5.7.0 | MIT |
| `ufbx/` | ufbx/ufbx | v0.23.1 | MIT (or Unlicense) |
| `recastnavigation/` | recastnavigation/recastnavigation | v1.6.0 | zlib |
| `meshoptimizer/` | zeux/meshoptimizer | v1.3 | MIT |
| `manifold/` | elalish/manifold | v3.5.5 (core only) | Apache-2.0 |
| `fastnoise-lite/` (Rust crate, patched to Godot's C++ rounding; M21 21.29) | Auburn/FastNoiseLite | crates.io 1.1.1 | MIT |

Downloaded (not vendored) toolchains, pinned with SHA-256:

| Tool | Pin | License |
|---|---|---|
| Slang (`slangc`) | `tools/slang/slang.toml` (v2026.22), fetched by `just slang-fetch` | Apache-2.0 WITH LLVM-exception |

Bundled fonts (files, not code; OFL-1.1 is accepted for font files only, ADR-0060 U8). They live with the crate that embeds them, beside their license and a VENDOR.md:

| Directory | Upstream | Version | License |
|---|---|---|---|
| `crates/concordia-ui/fonts/` | notofonts/latin-greek-cyrillic (Noto Sans, Noto Sans Mono; unhinted TTF) | NotoSans-v2.015, NotoSansMono-v2.014 | SIL OFL 1.1 |

Editor UI runtime npm dependencies (`editor/ui/package.json`, exact pins, `pnpm-lock.yaml`; not vendored; checked by hand against ADR-0022's permissive-only rule, as nothing checks npm licences yet):

| Package | Version | License |
|---|---|---|
| `@tauri-apps/api` | 2.12.4 | Apache-2.0 OR MIT |
| `react`, `react-dom` | 19.3.1 | MIT |
| `zustand` | 5.1.0 | MIT |
| `@xyflow/react` (graph panel, M4 4.11) | 12.12.1 | MIT |
| `@dagrejs/dagre` (graph auto-layout, M4 4.11; depends on `@dagrejs/graphlib`, MIT) | 1.1.8 | MIT |
