"""Concordia's Unreal exporter: writes levels and what they use to an `.ixbundle` (ADR-0124).

The pure modules (`canonical`, `paths`, `tables`, `level`, `materials`, `oracle`, `manifest`,
`bundle`, `trace`, `sample`) never import `unreal`, so the synthetic bundle generator and the tests
use them as they are. `editor`, `gltf`, `orchestrate`, `menu`, `pie` and `build_sample` talk to
the editor. Our own code, MIT OR
Apache-2.0.
"""
