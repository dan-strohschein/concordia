// Colour grading (M16 16.3b, ADR-0342; `post/grade.rs`). Mirrors concordia_render_types::grading (the
// CPU reference; a test keeps them equal). The grade buffer (`grade_data`) holds float4 rows:
// 0–2 the white balance matrix; 3–17 the shadows', midtones' and highlights' saturation,
// contrast, gamma, gain and offset; 18 (shadows_max, highlights_min, lut_intensity, 0); 19 and 20
// the LUT's domain, its bindless index and size in the `w` bits; 21 the display adjustment
// (brightness, contrast, saturation, 0; M21 21.99).
module grade;

import bindless;
import lut;

static const float MIDDLE_GREY = 0.18;
static const float3 GRADE_LUMA = float3(0.2126, 0.7152, 0.0722);
// Each step's largest value (`MAX_GRADED`): extreme powers stay finite.
static const float MAX_GRADED = 65504.0;

// The grade buffer's float4 `i`.
float4 grade_row(uint buffer, uint i) { return ((float4*)g_buffers.ptr[buffer])[i]; }

// Range `set`'s correction of `c`: saturation, contrast, gamma, gain, offset (each step within
// 0..MAX_GRADED).
float3 grade_correct(uint buffer, uint set, float3 c) {
    uint at = 3 + set * 5;
    float y = dot(c, GRADE_LUMA);
    float3 v = clamp(y + (c - y) * grade_row(buffer, at).xyz, 0.0, MAX_GRADED);
    v = clamp(pow(v / MIDDLE_GREY, grade_row(buffer, at + 1).xyz) * MIDDLE_GREY, 0.0, MAX_GRADED);
    v = clamp(pow(v, 1.0 / grade_row(buffer, at + 2).xyz), 0.0, MAX_GRADED);
    return clamp(v * grade_row(buffer, at + 3).xyz + grade_row(buffer, at + 4).xyz, 0.0, MAX_GRADED);
}

// Hermite smoothstep of `x` from `e0` to `e1`.
float grade_smooth(float e0, float e1, float x) {
    float t = saturate((x - e0) / (e1 - e0));
    return t * t * (3.0 - 2.0 * t);
}

// White balance and the luminance-weighted ranges on pre-exposed linear HDR `c`.
public float3 grade_hdr(uint buffer, float3 c) {
    float3 b = float3(dot(grade_row(buffer, 0).xyz, c), dot(grade_row(buffer, 1).xyz, c),
                      dot(grade_row(buffer, 2).xyz, c));
    float4 bounds = grade_row(buffer, 18);
    float y = dot(b, GRADE_LUMA);
    float shadows = 1.0 - grade_smooth(0.0, bounds.x, y);
    float highlights = grade_smooth(bounds.y, 1.0, y);
    float3 graded = grade_correct(buffer, 0, b) * shadows;
    graded += grade_correct(buffer, 1, b) * (1.0 - shadows - highlights);
    graded += grade_correct(buffer, 2, b) * highlights;
    return graded;
}

public float3 grade_srgb_encode(float3 x) {
    x = saturate(x);
    return select(x <= 0.0031308, x * 12.92, 1.055 * pow(x, 1.0 / 2.4) - 0.055);
}

public float3 grade_srgb_decode(float3 x) {
    x = saturate(x);
    return select(x <= 0.04045, x / 12.92, pow((x + 0.055) / 1.055, 2.4));
}

// The LUT on linear display values `display`: sampled on sRGB-encoded values (as LUTs are
// authored), blended there by the LUT intensity, and decoded back to linear.
public float3 grade_lut(uint buffer, float3 display) {
    float4 lo = grade_row(buffer, 19);
    float4 hi = grade_row(buffer, 20);
    LutDomain domain = { lo.xyz, hi.xyz };
    float3 e = grade_srgb_encode(display);
    float3 g = lut_sample(asuint(lo.w), asuint(hi.w), domain, e);
    return grade_srgb_decode(e + (g - e) * grade_row(buffer, 18).z);
}

// Test kernel (`post/grade.rs`): `grade_hdr` of each point into buffer `out` (float4 each).
struct GradeCheckPush { uint grade; uint points; uint out; uint count; };

[shader("compute")]
[numthreads(64, 1, 1)]
void grade_check(uint3 id : SV_DispatchThreadID, uniform GradeCheckPush push) {
    if (id.x >= push.count) { return; }
    float3 c = ((float4*)g_buffers.ptr[push.points])[id.x].xyz;
    ((float4*)g_buffers.ptr[push.out])[id.x] = float4(grade_hdr(push.grade, c), 0.0);
}

// Godot's display adjustment (M21 21.99; `DisplayAdjustment::apply`): brightness, contrast around
// 0.5 and saturation on the sRGB-encoded `display` (linear, 0..1), clamped.
public float3 grade_display(uint buffer, float3 display) {
    float4 a = grade_row(buffer, 21);
    float3 e = grade_srgb_encode(display) * a.x;
    e = 0.5 + (e - 0.5) * a.y;
    float y = dot(e, GRADE_LUMA);
    return grade_srgb_decode(y + (e - y) * a.z);
}

// Test kernel (`post/grade.rs`): `grade_lut` of each point (linear display values).
[shader("compute")]
[numthreads(64, 1, 1)]
void grade_lut_check(uint3 id : SV_DispatchThreadID, uniform GradeCheckPush push) {
    if (id.x >= push.count) { return; }
    float3 c = ((float4*)g_buffers.ptr[push.points])[id.x].xyz;
    ((float4*)g_buffers.ptr[push.out])[id.x] = float4(grade_lut(push.grade, c), 0.0);
}
