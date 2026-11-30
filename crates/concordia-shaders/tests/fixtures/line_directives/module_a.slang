// Sparx #line spike (M11 11.0): a module whose line 5 is a deliberate type error.
// tests/line_directives.rs pins that the error is reported here, at line 5.
float module_a(float x)
{
    float3 v = float2(x, x);
    return v.x;
}
