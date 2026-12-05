# xatlas-sys: agent guide (M15 spike 15.0b; throwaway, not merged)

## Purpose
Raw FFI to vendored xatlas (jpcy/xatlas, MIT) built with `cc`, plus a checked wrapper (`safe::unwrap`) so the M15 spike can measure xatlas as Concordia's unwrapper: quality on the 15.0a corpus and, above all, determinism.

## Public entry points
- `safe::unwrap`, `safe::Options`, `safe::Variant` (`SingleThreaded` = `XA_MULTITHREADED=0`, `MultiThreaded(n)` with n in 2..=256), `safe::Unwrapped`
- `XatlasError`, `XATLAS_COMMIT`
- `ffi`: the hand-written C API (`ffi::mt`, `ffi::st`), `cm_xa_set_threads`, `cm_xa_struct_size`

## Invariants
- xatlas is pinned (`third_party/xatlas/VENDOR.md`) and unmodified. Compiled twice into one archive: the single-threaded copy is renamed (`xatlas_st`, `xatlasSt*`) by `shim/xatlas_st_rename.h`. C++14 (the single-threaded scheduler needs it), `-O2`, `-ffp-contract=off`, no exceptions or RTTI.
- `shim/xatlas_libm.h` is force-included: `sinf`, `cosf`, `acosf`, `atan2f` go to Rust `libm`; `qsort` goes to a fixed stable merge sort (OpenNL's comparator never returns < 0); `std::thread::hardware_concurrency` is renamed so the wrapper sets the thread count. `sqrtf`, `sqrt`, `fabsf`, `fabs`, `floorf`, `ceilf` are IEEE-exact and stay native. `tests/smoke.rs` checks the archive imports none of the redirected names.
- Calls are serialised by a mutex (the thread count is process-global). Multi-threaded needs ≥ 2 threads: xatlas always starts one worker beside the caller, and with `hardware_concurrency() == 1` its thread-locals have one slot for two threads.
- xatlas is not scale-invariant (absolute area and weld epsilons): callers should pre-scale to a mean triangle area of 1 (see the report example's `--unit-area`).
- The wrapper validates index count and range, finite positions, resolution, padding and threads; it never panics on bad input.

## How to test
`cargo nextest run -p xatlas-sys`. Report: `cargo run --release -p xatlas-sys --example spike_report [-- --no-time] [--png <dir>]`.

## References
- xatlas (MIT): its source (read to find order-dependence), header and README. Thekla/NVIDIA Texture Tools heritage per its README. No non-open-source engine code was consulted.
