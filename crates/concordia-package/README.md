# concordia-package

Packaging for Concordia games: the cook gathers the derived data a game's scenes reach (no sources, no editor or agent files), and the chunked pack stores it content-addressed (blake3), compressed per entry and memory-mapped, behind a text `package.ron`. A packaged game reads it through `concordia_assets::PackSource` and never imports.

See `AGENTS.md` for the format, invariants and tests.
