# AI Agent Guide — wt-main

This project uses AID (Agent Interface Documents) for structured code documentation.
AID files reduce the code you need to read by documenting function signatures, call
graphs, workflows, invariants, and failure modes.

## How to Use

1. **Start with a context bundle**: `squire context "<task>" --budget 8k` returns the relevant
   symbols ranked by graph distance and risk, with @key_risks/invariants first, sized to the budget.
   Work from it; fetch anything listed as omitted with `squire show <name>`.
2. **Fall back to the manifest**: If the bundle is LOW/UNCLEAR confidence or you need the wider map,
   read `.aidocs/manifest.aid` for the full package map
3. **Read AID before source**: For any package, read its `.aid` file first — it has
   function signatures (@fn), call graphs (@calls), workflows (@workflow), and known
   issues (@antipatterns)
4. **Read targeted source**: Use `squire show <symbol>` to extract just the function you need
   instead of reading entire files. Use `squire excerpt file.go:Func1,Func2` for file-centric extraction.
5. **Query the graph**: Use `squire query` to trace dependencies without reading source:
   - `squire query callstack <function> --up` — who calls this?
   - `squire query callstack <function> --down` — what does this call?
   - `squire query depends <Type>` — what depends on this type?
   - `squire query field <Type.Field>` — what reads or writes this field?
   - `squire query errors <ErrorType>` — what produces this error?
   - `squire query effects <function>` — what side effects does this have?
   - `squire query search <pattern>` — find by name
6. **Analyze changes**: Use `squire impact` to check blast radius before pushing.
   Use `squire estimate <Symbol>` to size implementation work.
   Use `squire stale` to check which AID claims have outdated source references.
7. **Refactor with precision**: Use `squire refactor` for codebase-wide changes:
   - `squire refactor rename <old> <new>` — rename across all files
   - `squire refactor move <symbol> <dest>` — move between packages
   - `squire refactor propagate <fn> <error>` — add error return through callers
   - `squire refactor extract <fn> <package>` — extract function and deps to new package

## This Project

- **Language:** Rust
- **Packages:** 96 (see manifest.aid for full list)
- **Graph:** 18686 nodes, 12749 call edges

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
