# concordia-photon

Photon's renderer-free parts: the surface cache's cards, placed per mesh so every surface is seen by one; the atlas they share, allocated deterministically; and the per-frame capture budget. CPU models, tested without a GPU; the GI passes that use them live in `concordia-render`.

See `AGENTS.md` for invariants, tests and references.
