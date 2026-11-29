// Conformance (M9 9.0b3): 3D textures through the bindless `tex3d` tables.
import bindless;

struct VolumePush { uint volume; uint out; uint side; uint pad; };

// Samples the volume's centre with the linear clamp sampler and stores the float4.
[shader("compute")]
[numthreads(1, 1, 1)]
void sample_volume(uint3 id : SV_DispatchThreadID, uniform VolumePush push) {
    float4 v = g_textures.tex3d[push.volume].SampleLevel(
        g_textures.samplers[SAMPLER_LINEAR_CLAMP], float3(0.5, 0.5, 0.5), 0.0);
    float4* out = (float4*)g_buffers.ptr[push.out];
    out[0] = v;
}

// Writes x + 10 y + 100 z into every texel of a `side`³ storage volume.
[shader("compute")]
[numthreads(4, 4, 4)]
void write_volume(uint3 id : SV_DispatchThreadID, uniform VolumePush push) {
    if (any(id >= push.side)) { return; }
    g_storage.tex3d[push.volume][id] = float4(float(id.x + 10 * id.y + 100 * id.z), 0.0, 0.0, 1.0);
}

// Reads every texel of a `side`³ volume back (a later dispatch) into a buffer of floats.
[shader("compute")]
[numthreads(4, 4, 4)]
void read_volume(uint3 id : SV_DispatchThreadID, uniform VolumePush push) {
    if (any(id >= push.side)) { return; }
    float* out = (float*)g_buffers.ptr[push.out];
    out[id.x + push.side * (id.y + push.side * id.z)] = g_storage.tex3d[push.volume][id].x;
}
