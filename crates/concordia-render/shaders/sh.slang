// SH9 irradiance from nine pre-convolved coefficients (Ramamoorthi and Hanrahan 2001): the forward
// pass's environment, probe GI's sky and the surface cache's missed rays share it (M9 9.4b).
module sh;

public float3 sh9_irradiance(float4 c[9], float3 n) {
    float3 e = c[0].rgb * 0.282095
        + c[1].rgb * 0.488603 * n.y + c[2].rgb * 0.488603 * n.z + c[3].rgb * 0.488603 * n.x
        + c[4].rgb * 1.092548 * n.x * n.y + c[5].rgb * 1.092548 * n.y * n.z
        + c[6].rgb * 0.315392 * (3.0 * n.z * n.z - 1.0) + c[7].rgb * 1.092548 * n.x * n.z
        + c[8].rgb * 0.546274 * (n.x * n.x - n.y * n.y);
    return max(e, 0.0);
}

// Nine coefficients from `rows` (a buffer's float4 rows).
public float3 sh9_irradiance_at(float4* rows, float3 n) {
    float4 c[9];
    [ForceUnroll]
    for (uint i = 0; i < 9; i++) { c[i] = rows[i]; }
    return sh9_irradiance(c, n);
}
