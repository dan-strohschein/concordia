# fastnoise-lite (vendored)

- Upstream: https://github.com/Auburn/FastNoiseLite (`Rust/`), the official Rust port, as
  published on crates.io: `fastnoise-lite` 1.1.1.
- License: MIT (the header of `src/lib.rs`; Copyright 2023 Jordan Peck and contributors).
- Copied: `src/lib.rs` (trailing whitespace stripped, as `cargo fmt --check` reads it), `README.md`, and `Cargo.toml` (the crate's `Cargo.toml.orig`, plus an empty `[workspace]` so it builds outside the engine's).
- Used by: `concordia-script-guest`'s `noise` module (M21 21.29), Godot's `FastNoiseLite` for
  gameplay scripts.

## Why vendored

Level generation must match Godot's noise bit for bit. Godot 4 ships the C++ FastNoiseLite 1.1.0
(`thirdparty/misc/FastNoiseLite.h`; algorithmically the same as C++ 1.1.1). The Rust port
rewrote one step of 3D OpenSimplex2 into an equal-in-exact-arithmetic form that rounds
differently, so a few 3D samples differed from Godot's by a few ULPs (caught by
`crates/concordia-script-guest/tests/noise.rs` against Godot 4.7's own output).

## Patches (each marked `Concordia patch` in `src/lib.rs`)

1. `single_open_simplex_2` (3D noise): the second corner uses the C++ form,
   `b = a + 1; b -= sign * 2 * x1; if b > 0`, instead of `b = a + ax0 + ax0; if b > 1 { b - 1 }`.
2. The same function: `a += (0.75 - ax0) - (ay0 + az0)` (C++'s association) instead of
   `a = a + (0.75 - ax0) - (ay0 + az0)`.
3. The 3D OpenSimplex2 domain-warp gradient: the same second-corner form as patch 1.
4. Cellular 2D and 3D start both distances at C++'s `1e10`, not `f32::MAX` (differs only with
   jitters near 1e5 and above).

A function-by-function review against the C++ found nothing else that changes a finite result:
the lookup tables, constants, hashes, transforms, fractals and other generators match. Left as
is: `f32::min`/`max` where C++ uses `a < b ? a : b` (they differ only for NaN inputs) and `abs`
of -0.0. Parity also assumes Godot's build doesn't fuse multiply-adds (x86-64 builds don't).

Regenerate the parity fixture with `just godot-noise-oracle` (needs Godot 4.7).
