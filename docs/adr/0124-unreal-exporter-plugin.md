# ADR-0124: Unreal exporter plugin
- Status: Proposed (M5 refinement, 2026-12-03; completed by steps 5.10 and 5.11)
- Date: 2026-12-03

## Decision
- **The plugin** is `tools/unreal-exporter/ConcordiaExporter`, UE 5.4+, our own code against public plugin APIs. Python does the orchestration; a thin C++ module dumps Blueprints, material graphs and landscapes; a commandlet runs it headless.
- **The bundle** is glTF-first: `.ixbundle` holds GLB per asset plus JSON metadata validated against ADR-0120's schema. All mapping logic lives in Rust (`concordia-import-unreal`), where it is TDD'd in CI.
- `/Engine` and `/Script` content is never exported; references to it become named references that map to engine defaults with a report entry.
- **Distribution:** source only, MIT OR Apache-2.0, pending the backlog's plugin-terms review. No `.uasset` is committed; the sample is rebuilt by `build_sample.py`.
- **CI** tests the importer against a synthetic bundle generated from our shared sources. The author's real editor export is a pre-release check.
