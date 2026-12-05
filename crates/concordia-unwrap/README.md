# concordia-unwrap

Automatic UV generation for Concordia (M15). `unwrap` cuts a triangle mesh into charts, flattens each with least squares conformal maps and packs them, padded, into the unit square, deterministically at any thread count; `remap` carries other vertex streams through the seam splits. It also provides the UV quality metrics (Sander et al. 2001 stretch, flips, overlaps, charts, packing utilisation, seam length), a deterministic `uv_hash`, and a dev-only reference corpus of meshes behind the `corpus` feature.

See `AGENTS.md` for invariants, tests and references, and ADR-0320 for the method.
