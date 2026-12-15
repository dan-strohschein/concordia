// Sparx simulation ABI (M11 11.6, ADR-0241): what the generated Spawn and Update kernels
// (`concordia-sparx` codegen, template v2) and the fixed passes (`concordia-render`'s
// `sparx_passes.slang`) share. `concordia_render::sparx::sim::SparxSimPush` mirrors the push.
//
// A pool holds `slices` instances of one emitter definition; instance slice `s` owns pool bytes
// `s * SPARX_POOL_BYTES` on, and words `s * capacity` on of the dead, alive, next and flags lists.
module sparx_sim;

import bindless;

// Threads per group of every Sparx pass, and groups per dispatch row (larger dispatches are 2D).
public static const uint SPARX_GROUP = 64;
public static const uint SPARX_ROW_GROUPS = 65535;

// Counters, SPARX_COUNTER_WORDS per slice: the five of ADR-0241 item 1, then the current step's.
public static const uint SPARX_ALIVE = 0;
public static const uint SPARX_DEAD = 1;
public static const uint SPARX_SPAWNED = 2; // the spawn counter: the next particle's Id
public static const uint SPARX_KILLED = 3;
public static const uint SPARX_DROPPED = 4;
public static const uint SPARX_SPAWN_NOW = 5; // spawned this step
public static const uint SPARX_WORK_NOW = 6; // listed this step (alive + spawned)
public static const uint SPARX_COUNTER_WORDS = 8;

// Per step and slice, SPARX_RECORD_WORDS words uploaded by the CPU.
public static const uint SPARX_RECORD_FLAGS = 0;
public static const uint SPARX_RECORD_REQUESTED = 1; // particles the rules and bursts ask for
public static const uint SPARX_RECORD_TICK = 2;
public static const uint SPARX_RECORD_SEED_LO = 3;
public static const uint SPARX_RECORD_SEED_HI = 4;
public static const uint SPARX_RECORD_DT = 5; // float bits
public static const uint SPARX_RECORD_SPAWN_AGE = 6; // emitter age at the step's start (float)
public static const uint SPARX_RECORD_UPDATE_AGE = 7; // emitter age at the step's end (float)
// Where the step's spawns are placed along the instance's movement (`sim::SpawnPlacement`,
// fractions from last tick's transform to this tick's): the first `trail` at `first + j * spacing`,
// the rest at `rest` (floats but `trail`).
public static const uint SPARX_RECORD_PLACE_FIRST = 8;
public static const uint SPARX_RECORD_PLACE_SPACING = 9;
public static const uint SPARX_RECORD_PLACE_TRAIL = 10;
public static const uint SPARX_RECORD_PLACE_REST = 11;
// The source of an emitter spawning at another's particles (`SpawnRule::FromParticles`): `each`
// spawns per source particle (0: no source), the source pool's counters, current alive list and
// attributes (bindless indices), its slice and capacity, and the byte addresses of the slice's
// `position` and `Id` regions.
public static const uint SPARX_RECORD_SOURCE_EACH = 12;
public static const uint SPARX_RECORD_SOURCE_COUNTERS = 13;
public static const uint SPARX_RECORD_SOURCE_ALIVE = 14;
public static const uint SPARX_RECORD_SOURCE_ATTRIBUTES = 15;
public static const uint SPARX_RECORD_SOURCE_SLICE = 16;
public static const uint SPARX_RECORD_SOURCE_CAPACITY = 17;
public static const uint SPARX_RECORD_SOURCE_POSITION = 18;
public static const uint SPARX_RECORD_SOURCE_ID = 19;
public static const uint SPARX_RECORD_WORDS = 20;

// Record flags.
public static const uint SPARX_ACTIVE = 1; // an instance owns the slice
public static const uint SPARX_PAUSED = 2; // hidden and PauseWhenHidden: no spawn, no update
public static const uint SPARX_VISIBLE = 4; // inside the view: drawn

// Vertices per particle in the finalized draw arguments (a two-triangle quad; 11.8 pulls them).
public static const uint SPARX_VERTICES = 6;

// Bindless buffer indices and sizes, the same for every pass of one pool and step.
public struct SparxSimPush
{
    public uint attributes; // the pool's attribute regions
    public uint params; // `param_words` words per slice: the effect's parameters
    public uint records; // SPARX_RECORD_WORDS per slice and step
    public uint counters; // SPARX_COUNTER_WORDS per slice
    public uint dead; // the dead stacks
    public uint alive; // this step's alive lists
    public uint next; // the other alive lists (compaction's output)
    public uint flags; // one survival flag per listed particle; zero elsewhere
    public uint prefix; // the flags' exclusive sums (`slices * capacity + 1`)
    public uint spawn_counts; // per slice, then their exclusive sums in `spawn_prefix`
    public uint spawn_prefix;
    public uint work_counts; // per slice, then their exclusive sums in `work_prefix`
    public uint work_prefix;
    public uint dispatch; // indirect dispatch arguments: spawn at word 0, update at word 3
    public uint draws; // DrawIndirect arguments, 4 words per slice
    public uint interfaces; // data interface bindings (M11 11.10's seam; 0 until then)
    public uint slices;
    public uint capacity;
    public uint record_base; // this step's first record: step * slices
    public uint param_words;
};

public uint* sparx_buffer(uint index)
{
    return g_buffers.ptr[index];
}

// The linear thread index of a (possibly 2D) Sparx dispatch.
public uint sparx_thread(uint3 tid)
{
    return tid.y * (SPARX_ROW_GROUPS * SPARX_GROUP) + tid.x;
}

// The slice whose run of the exclusive sums `prefix` (`slices + 1` words) holds item `t`
// (`t < prefix[slices]`): the last `s` with `prefix[s] <= t`.
public uint sparx_slice_of(uint* prefix, uint slices, uint t)
{
    uint lo = 0u;
    uint hi = slices;
    while (hi - lo > 1u)
    {
        uint mid = (lo + hi) / 2u;
        if (prefix[mid] <= t)
        {
            lo = mid;
        }
        else
        {
            hi = mid;
        }
    }
    return lo;
}

// Word `word` of slice `s`'s record for this step.
public uint sparx_record(SparxSimPush push, uint s, uint word)
{
    return g_buffers.ptr[push.records][(push.record_base + s) * SPARX_RECORD_WORDS + word];
}

// Word `word` of slice `s`'s counters.
public uint sparx_counter(SparxSimPush push, uint s, uint word)
{
    return g_buffers.ptr[push.counters][s * SPARX_COUNTER_WORDS + word];
}
