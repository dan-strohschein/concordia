# concordia-evolve

Evolve's pure plugin model (M6, ADR-0011, ADR-0141): the `evolve.toml` plugin manifest, the `[plugins]` section of `concordia.toml`, dependency resolution with semver ranges and a deterministic load order, the canonical `evolve.lock` with BLAKE3 content hashes, grants and human approvals, and licence checks against the engine's permissive policy. Nothing here loads code: the native and WASM hosts (6.3, 6.4) and the engine integration (6.5b) build on it.

See `AGENTS.md` for the three formats, invariants, tests and references.
