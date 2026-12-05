// Colour grading (M16 16.3b, ADR-0342; `grade.rs`). Mirrors concordia_render_types::grading (the
// CPU reference; a test keeps them equal). STUB (red): grades nothing yet.
module grade;

import bindless;
import lut;

// The grade buffer's float4 `i` (`grade_data`'s layout).
float4 grade_row(uint buffer, uint i) { return ((float4*)g_buffers.ptr[buffer])[i]; }

// White balance and the luminance-weighted ranges on pre-exposed linear HDR `c`.
public float3 grade_hdr(uint buffer, float3 c) { return c; }

// The LUT on linear display values `display`, blended by the grade's LUT intensity.
public float3 grade_lut(uint buffer, float3 display) { return display; }

// Test kernel (`grade.rs`): `grade_hdr` of each point into buffer `out` (float4 each).
struct GradeCheckPush { uint grade; uint points; uint out; uint count; };

[shader("compute")]
[numthreads(64, 1, 1)]
void grade_check(uint3 id : SV_DispatchThreadID, uniform GradeCheckPush push) {
    if (id.x >= push.count) { return; }
    float3 c = ((float4*)g_buffers.ptr[push.points])[id.x].xyz;
    ((float4*)g_buffers.ptr[push.out])[id.x] = float4(grade_hdr(push.grade, c), 0.0);
}
