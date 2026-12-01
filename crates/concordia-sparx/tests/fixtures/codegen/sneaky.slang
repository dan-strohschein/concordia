// A fixture module that writes an attribute its descriptor doesn't declare (M11 11.4,
// `writing_an_undeclared_attribute_fails_to_compile`): `heat` is not among its writes.
void sneaky(in SneakyReads r, inout SneakyWrites w, SneakyParams p, SparxCtx ctx)
{
    w.velocity = r.velocity;
    w.heat = 1.0;
}
