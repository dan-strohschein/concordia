// Concordia's bindless ABI (ADR-0040, ADR-0045). Import this module and declare no other globals.
// Push constants are the entry point's only `uniform` parameter, named `push`:
//   void main(..., uniform MyPush push)
// Slots: 0 buffers (device pointers), 1 sampled textures + static samplers, 2 storage textures
// (same table), 3 push constants. On SPIR-V (ADR-0088) these are descriptor sets 0, 1 and 2, and
// the buffer table is a storage buffer of addresses (a std140 uniform block would be 256 KiB).
module bindless;

public static const uint BINDLESS_CAPACITY = 16384;

// Static samplers (concordia_rhi::StaticSampler): g_textures.samplers[SAMPLER_*].
public static const uint SAMPLER_LINEAR_REPEAT = 0;
public static const uint SAMPLER_LINEAR_CLAMP = 1;
public static const uint SAMPLER_NEAREST_CLAMP = 2;
public static const uint SAMPLER_NEAREST_REPEAT = 3;

#ifdef CONCORDIA_SPIRV
public struct BufferTable { public StructuredBuffer<uint*> ptr; };
#else
public struct BufferTable { public uint* ptr[BINDLESS_CAPACITY]; };
#endif
// 3D textures (M9 9.0b3) have their own index space of BINDLESS_3D_CAPACITY slots, `tex3d`: on
// Metal after the samplers in the shared texture table (the storage view skips the samplers'
// entries), on SPIR-V set 1 binding 2 and set 2 binding 1.
public static const uint BINDLESS_3D_CAPACITY = 1024;

public struct TextureTable {
    public Texture2D<float4> tex[BINDLESS_CAPACITY];
    public SamplerState samplers[4];
    public Texture3D<float4> tex3d[BINDLESS_3D_CAPACITY];
};
#ifdef CONCORDIA_SPIRV
public struct StorageTable {
    public RWTexture2D<float4> tex[BINDLESS_CAPACITY];
    public RWTexture3D<float4> tex3d[BINDLESS_3D_CAPACITY];
};
#else
public struct StorageTable {
    public RWTexture2D<float4> tex[BINDLESS_CAPACITY];
    SamplerState _samplers[4];
    public RWTexture3D<float4> tex3d[BINDLESS_3D_CAPACITY];
};
#endif

public ParameterBlock<BufferTable> g_buffers;
public ParameterBlock<TextureTable> g_textures;
public ParameterBlock<StorageTable> g_storage;
