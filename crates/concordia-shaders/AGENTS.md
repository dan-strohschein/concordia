# concordia-shaders: agent guide

## Purpose
Compiles Slang shaders to MSL or SPIR-V with the pinned toolchain (ADR-0045), exposes reflection, checks Rust mirrors of shader structs, caches results by content, and hot-reloads modules.

## Public entry points
- `ShaderCompiler` (trait), `SlangcCompiler`, `SlangToolchain::locate()` (`SLANG_DIR` or `target/toolchain/slang/<pin>`)
- `CompileRequest`, `Stage`, `Target`, `ShaderModule` (`source()` → `concordia_rhi::ShaderSource`), `ShaderCode`
- `ShaderReflection` (`threads_per_group`, `bindings`, `push`), `StructLayout`, `FieldLayout`
- `CachedCompiler`, `ShaderCache` (implemented by `concordia_core::ddc::Ddc`), `cache_key`, `dependencies`
- `shader_struct!`, `ShaderStruct`, `check_layout`
- Precompiled shaders (M19 19.2, ADR-0400 D3): `ShaderRoots` (named shader folders; `with(name, dir)`, `key(&CompileRequest) -> RequestKey`), `RequestKey` (the logical key: `file` and `modules` as `root:relative`, entry, stage, target, defines; no absolute path; `digest()` is a pack's entry name, pinned by `tests/precompiled.rs`), `ShaderStore` (`get(&RequestKey) -> Option<Vec<u8>>`, a cooked pack implements it; `MemoryStore`; `module_bytes`), `PrecompiledCompiler` (answers from a store; a miss is `ShaderError::MissingVariant` naming the key; a module of the other target is refused), `RecordingCompiler` (the discovery pass: `recorded()` -> `Recorded { keys, unkeyed }`), `UnavailableCompiler` (fails every compile, for builds with none), `dev_compiler(ddc)` (the one place the engine locates `slangc`: `CachedCompiler` over the project DDC). `ShaderCompiler` is implemented for `Arc<T>` and `Box<T>`.
- `ShaderLibrary` (`load`, `get`, `on_files_changed` → `ReloadOutcome`); nothing in the engine calls it yet (the renderer compiles through `ShaderCompiler`; M7 Phase 7.0e, ADR-0162, plans the wiring)
- `builtin_dir()` (`shaders/bindless.slang`; `shaders/wrap.slang`: `wrap(a, n)` for `int`, `int2`, `int3`, the Euclidean remainder in [0, n), M8 8.12b; `shaders/fog_medium.slang`: `FogMedium`, `fog_extinction`, `fog_optical_depth`, `fog_distance_for_depth`, `fog_phase`, `concordia_render_types::Fog` step for step, shared by the renderer's froxel volume and the path tracer, M9 9.8a2; `shaders/dispatch.slang`: `dispatch_index(SV_DispatchThreadID, size)` and `dispatch_group(SV_GroupID)`, the flat index of a dispatch folded by `concordia_rhi::dispatch_rows`, M5)
- `conformance::SlangShaders::new(Target)` (feature `conformance`): the RHI conformance suite's `ShaderProvider`, shared by every backend (M4 4.1v(a))

## Invariants
- **Never `%` a signed value that can be negative; call `wrap` (M8 8.12b).** NVIDIA's driver (580) computes `OpSRem` with a negative dividend as if it were unsigned (-512 mod 12 came back 8, not 4), while lavapipe and Metal follow C. `wrap` takes only unsigned remainders. Slang's SPIR-V is correct; the driver isn't, and lavapipe can't catch it: only `concordia-render`'s `signed_wrap_is_euclidean_on_the_gpu` on NVIDIA does.
- Every SPIR-V compile defines `CONCORDIA_SPIRV` (`SPIRV_DEFINE`); `bindless.slang` then declares the buffer table as a storage buffer of addresses at set 0 binding 0 (ADR-0088). MSL output is unchanged (`tests/bindless_spirv.rs`).
- Shader ABI: `import bindless;`, no other globals, and push constants as the entry point's single `uniform push` parameter. On Metal: slots 0/1/2 are the tables and 3 is push (tested).
- Cache keys cover the compiler version, target, stage, entry, defines and every dependency's contents; entries are written atomically in the DDC layout.
- A failed reload never replaces a working module.
- Mesh and object stages (M4 4.3b): on Metal the object stage takes the same slots (tables 0–2, push 3). A mesh stage writes each output vertex as a whole struct (Metal's rule; field-wise writes fail to compile for MSL). Don't use per-primitive outputs: Slang 2026.22 can't decorate the fragment input `PerPrimitiveEXT`, so Vulkan's interfaces wouldn't match (both pinned in `tests/compile.rs`).
- Generated Slang marks each pasted module with `#line 1 "<module path>"`; `slangc` then reports `Diagnostic.file` and `line` at the module, on MSL and SPIR-V (`tests/line_directives.rs`, M11 11.0).
- Rust mirrors of shader structs are `#[repr(C)]` and checked with `check_layout` (Metal `float3` is 16 bytes, 16-byte aligned).
- A Metal mesh function's outputs fit `METAL_MAX_MESH_BYTES` (32768): `metal_mesh_bytes(msl)` is `NV · sizeof(V) + NP · sizeof(P)` in MSL's layout, indices not counted (M21 21.102, ADR-0537; measured on an M3 Pro). Keep flat integers together, after the vectors: a lone `uint` before a vector pads to 16 bytes.
- No fragment entry takes an `out` parameter: Slang's MSL then puts `[[stage_in]]` on a pointer, which Apple's compiler refuses; `check_metal_stage_in(msl)` catches it on Linux (M21 21.120). Return every output, depth included, in the result struct.
- `shadow_near.slang` (M7): `near_reach`, the shader twin of `concordia_render_types::near_reach`; change both together.

## How to test
`just slang-fetch && cargo nextest run -p concordia-shaders` (GPU hot-reload tests need Metal; they skip without a device unless `CONCORDIA_REQUIRE_GPU=1`).

**Other crates' tests compile through a shared cache.** `concordia_testkit::shaders::shader_compiler()` (feature `shaders`) is `CachedCompiler` over `SlangcCompiler` with a DDC at `target/test-shader-ddc` (or `CONCORDIA_TEST_SHADER_DDC`), shared by every test process: a GPU test that built three renderers ran `slangc` 180 times, about 88% of its time. Use it in every test that needs shaders compiled; keep the bare `SlangcCompiler` only in tests of the compiler or the cache (this crate's own). Stale hits can't happen: the key covers the slangc version, target, arguments, defines and every dependency's contents (`concordia-render`'s `every_render_shader_import_is_in_its_cache_key` checks the scanner finds every import). Clear it with `rm -rf target/test-shader-ddc` (or `cargo clean`); CI starts cold.

## Common tasks
- **Write a shader:** import `bindless`, take `uniform YourPush push`, and mirror `YourPush` in Rust with `shader_struct!` plus a `check_layout` test.
- **Upgrade Slang:** edit `tools/slang/slang.toml` (version and SHA-256s from the release), run `just slang-fetch`, then the shader and conformance tests.

## Don'ts
- Don't declare global constant buffers for push constants (Slang orders a file's globals before imported ones).
- Don't call `slangc` outside `SlangcCompiler`.
- Don't locate the toolchain in a module: take an injected `Arc<dyn ShaderCompiler>` (`dev_compiler` is built once by the composition; 19.2).
- Don't build a bare `SlangcCompiler` in a test that only needs compiled shaders; use `concordia_testkit::shaders::shader_compiler()`.

**SPIR-V capabilities the device doesn't enable are refused (M21 21.115).** `SlangcCompiler` runs `spirv_caps::refuse_unenabled` on every SPIR-V output: Float16, Int16, Int8 and the 16-bit storage capabilities fail with `ShaderError::Capability` naming the shader, because `concordia-rhi-vulkan` never enables `shaderFloat16`/`shaderInt16`/`shaderInt8` (only `shaderInt64`). Avoid `half`, `f16tof32`/`f32tof16` and 16-bit integer types; decode packed halves with 32-bit ops (`tonemap.slang`'s `half_bits_to_float`). If the device ever enables one, remove it from `UNENABLED`. A module cached in a DDC before this check is served unchecked; CI starts cold.

## References
- Slang user guide and reflection documentation (shader-slang.org); Metal Shading Language Specification 3.x (object and mesh functions); Apple WWDC22 "Transform your geometry with Metal mesh shaders"; the Khronos `VK_EXT_mesh_shader` specification (per-primitive interface matching).
- M21 21.102 (ADR-0537): Apple WWDC22 "Transform your geometry with Metal mesh shaders" (the `metal::mesh` budget) and the Metal pipeline error measured on an Apple M3 Pro (34816 refused against 32768).
- M21 21.44 (ADR-0459): `height_fog.slang` from Epic's public docs (Sky Light, Exponential Height Fog, Volumetric Fog, Directional Light cascaded shadow maps: Source Angle, Soft Source Radius, Cascade Distribution Exponent, Dynamic Shadow Distance, Cascade Transition Fraction) (Exponential Height Fog) and Godot's class reference (`Environment` depth fog and `fog_sky_affect`).
- M21 21.115: the SPIR-V specification (`OpCapability`, capability enumerants) and the Vulkan specification's SPIR-V environment appendix (capabilities and the features they require).

## Status
M19 19.2 (precompiled shaders, the request key); M1 phase 1.3; mesh and amplification stages M4 4.1v(c) (SPIR-V) and 4.3b (MSL).

## Engineering rules
These apply to every change, by humans and agents alike.
1. **TDD on every phase.** Write the tests first, see them fail, implement, then refactor.
2. **SOLID.** Depend on abstractions at crate boundaries; extend through traits rather than by editing callers.
3. **No duplicate functionality.** Before writing any implementation, search for existing functionality (grep, `cargo doc`, crate `AGENTS.md` files). Extend or refactor what exists; never write a parallel version.
4. **Single responsibility at every level:** function, type, module and crate.
5. **Small functions** that do one thing.
6. **Validate parameters.** Every function checks its inputs:
   - Rust: encode invariants in types (newtypes, enums, `NonZero*`); validate at boundaries and return `Result` with a descriptive error; use `debug_assert!` for internal invariants. Public APIs never panic on bad input.
   - TypeScript: strict types, plus runtime validation at API and IPC boundaries.
7. **Short comments.** One-line doc comments on public items; no essays, and no comments that restate the code.
8. **Idiomatic code.**
   - Rust: follow the Rust API Guidelines and keep it clippy-clean; `thiserror` in libraries, `anyhow` only in binaries and tests.
   - Editor UI: idiomatic React and TypeScript, with function components, hooks, strict mode, ESLint and Prettier.
