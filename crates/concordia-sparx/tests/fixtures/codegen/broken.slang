// A fixture module whose error is on line 7 (M11 11.4,
// `compile_error_names_the_module_file_and_line`).
void broken(in BrokenReads r, inout BrokenWrites w, BrokenParams p, SparxCtx ctx)
{
    float3 push = r.velocity * p.strength;
    // The next line names a variable that does not exist.
    w.velocity = push + missing_wind;
}
