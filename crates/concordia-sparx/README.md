# concordia-sparx

The GPU-free half of Sparx, Concordia's particle system: the `.vfx.ron` effect format, its canonical text and structural validation with JSON Pointer diagnostics, attribute layouts, the module contract with its built-in library and CPU mirrors, the project module importer, and template code generation: each emitter's Spawn and Update compute kernels, stored in the DDC and compiled to MSL and SPIR-V through an injected `KernelCompiler` (the engine's is `concordia-render::sparx`), with diagnostics at the module's file and line, and the `vfx` engine module: the `VfxEffect` component, `VfxBurst` signal, presentation-only `VfxRuntime`, the tick-locked particle clock, instance seeds and effect durations.

See `AGENTS.md` for invariants, tests and references.
