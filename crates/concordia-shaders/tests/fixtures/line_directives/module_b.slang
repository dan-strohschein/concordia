// Sparx #line spike (M11 11.0): a second module, with its deliberate type error on line 7.
// tests/line_directives.rs pins that the error is reported here, at line 7.

// (blank lines keep the error's line apart from module_a's.)
float module_b(float x)
{
    uint u = "not a number";
    return x + u;
}
