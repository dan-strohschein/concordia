# AI Agent Guide — concordia

This project uses AID (Agent Interface Documents) for structured code documentation.
AID files reduce the code you need to read by documenting function signatures, call
graphs, workflows, invariants, and failure modes.

## How to Use

1. **Start with the manifest**: Read `.aidocs/manifest.aid` for the full package map
2. **Read AID before source**: For any package, read its `.aid` file first — it has
   function signatures (@fn), call graphs (@calls), workflows (@workflow), and known
   issues (@antipatterns)
3. **Query the graph**: Use `squire query` to trace dependencies without reading source:
   - `squire query callstack <function> --up` — who calls this?
   - `squire query callstack <function> --down` — what does this call?
   - `squire query depends <Type>` — what depends on this type?
   - `squire query search <pattern>` — find by name
4. **Refactor with precision**: Use `squire refactor` for codebase-wide changes:
   - `squire refactor rename <old> <new>` — rename across all files
   - `squire refactor move <symbol> <dest>` — move between packages
   - `squire refactor propagate <fn> <error>` — add error return through callers

## This Project

- **Language:** Rust
- **Also:** Slang (12 modules; `@lang slang` .aid files, entry points carry `@shader_stage`)
- **Packages:** 205 (see manifest.aid for full list)
- **Graph:** 43466 nodes, 32811 call edges

## AID Field Quick Reference

| Field | Meaning |
|-------|--------|
| @fn / @sig | Function signature |
| @calls | Functions this calls (for tracing call chains) |
| @type / @fields | Struct with its fields |
| @trait / @requires | Interface contract |
| @workflow / @steps | Multi-step data flow |
| @invariants | Constraints that always hold |
| @antipatterns | Common mistakes to avoid |
| @error_map | Error taxonomy with classification |
| @lock | Mutex documentation with ordering |
| @pre / @post | Preconditions and postconditions |
