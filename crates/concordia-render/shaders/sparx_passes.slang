// Sparx's fixed simulation passes (M11 11.6, ADR-0241 item 2), around each definition's generated
// Spawn and Update kernels: setup, args, compact and finalize per step, and init per new slice.
// Every list is written by one thread per item at an index from integer prefix sums (the shared
// `scan.slang`), so the result is the same on every run; no atomics.
import bindless;
import sparx_sim;

// `sparx_init`: slices [first, first + count) emptied. Each slice's dead stack holds every slot,
// `capacity - 1` at the bottom (so slots 0, 1, 2, ... are taken first), its counters are reset
// with the spawn counter at `first_id`, and its attribute region, lists and flags are zeroed.
struct SparxInitPush
{
    uint attributes;
    uint counters;
    uint dead;
    uint alive;
    uint next;
    uint flags;
    uint capacity;
    uint pool_words; // words of one slice's attribute region
    uint first;
    uint count;
    uint first_id;
    uint collide_flags; // M21 21.56
};

[shader("compute")]
[numthreads(64, 1, 1)]
void sparx_init(uint3 tid : SV_DispatchThreadID, uniform SparxInitPush push)
{
    uint per = max(push.pool_words, push.capacity);
    uint t = sparx_thread(tid);
    if (t >= per * push.count)
    {
        return;
    }
    uint s = push.first + t / per;
    uint k = t % per;
    if (k < push.pool_words)
    {
        sparx_buffer(push.attributes)[s * push.pool_words + k] = 0u;
    }
    if (k < push.capacity)
    {
        uint at = s * push.capacity + k;
        sparx_buffer(push.dead)[at] = push.capacity - 1u - k;
        sparx_buffer(push.alive)[at] = 0u;
        sparx_buffer(push.next)[at] = 0u;
        sparx_buffer(push.flags)[at] = 0u;
        sparx_buffer(push.collide_flags)[at] = 0u;
    }
    if (k < SPARX_COUNTER_WORDS)
    {
        uint value = 0u;
        if (k == SPARX_DEAD)
        {
            value = push.capacity;
        }
        if (k == SPARX_SPAWNED)
        {
            value = push.first_id;
        }
        sparx_buffer(push.counters)[s * SPARX_COUNTER_WORDS + k] = value;
    }
}

// `sparx_setup`, one thread per slice: the step's spawn count, the record's request (plus a
// sourced emitter's spawns at its source's particles, read from the source's counters) clamped to
// the free slots (the rest counted in `dropped`, never lost), and the listed count. A paused
// slice spawns nothing and lists its live particles, which `sparx_update` leaves untouched.
[shader("compute")]
[numthreads(64, 1, 1)]
void sparx_setup(uint3 tid : SV_DispatchThreadID, uniform SparxSimPush push)
{
    uint s = sparx_thread(tid);
    if (s >= push.slices)
    {
        return;
    }
    uint* counters = sparx_buffer(push.counters);
    uint c = s * SPARX_COUNTER_WORDS;
    uint flags = sparx_record(push, s, SPARX_RECORD_FLAGS);
    uint spawn = 0u;
    uint work = 0u;
    if ((flags & SPARX_ACTIVE) != 0u)
    {
        uint requested = (flags & SPARX_PAUSED) != 0u ? 0u : sparx_record(push, s, SPARX_RECORD_REQUESTED);
        // Spawning at another emitter's particles: `each` per particle of its source slice.
        uint each = sparx_record(push, s, SPARX_RECORD_SOURCE_EACH);
        if ((flags & SPARX_PAUSED) == 0u && each != 0u)
        {
            requested += each * sparx_source_listed(push, s);
        }
        spawn = min(requested, counters[c + SPARX_DEAD]);
        counters[c + SPARX_DROPPED] += requested - spawn;
        work = counters[c + SPARX_ALIVE] + spawn;
    }
    counters[c + SPARX_SPAWN_NOW] = spawn;
    counters[c + SPARX_WORK_NOW] = work;
    sparx_buffer(push.spawn_counts)[s] = spawn;
    sparx_buffer(push.work_counts)[s] = work;
}

// Groups for `n` threads, in rows of SPARX_ROW_GROUPS.
void sparx_write_groups(uint* out, uint at, uint n)
{
    uint groups = (n + SPARX_GROUP - 1u) / SPARX_GROUP;
    uint rows = max(1u, (groups + SPARX_ROW_GROUPS - 1u) / SPARX_ROW_GROUPS);
    out[at] = min(groups, SPARX_ROW_GROUPS);
    out[at + 1u] = groups == 0u ? 0u : rows;
    out[at + 2u] = 1u;
}

// `sparx_args`, one thread: the indirect dispatches of spawn (all slices' new particles) and of
// update and compact (all listed particles).
[shader("compute")]
[numthreads(1, 1, 1)]
void sparx_args(uint3 tid : SV_DispatchThreadID, uniform SparxSimPush push)
{
    uint* dispatch = sparx_buffer(push.dispatch);
    sparx_write_groups(dispatch, 0u, sparx_buffer(push.spawn_prefix)[push.slices]);
    sparx_write_groups(dispatch, 3u, sparx_buffer(push.work_prefix)[push.slices]);
}

// `sparx_compact`, one thread per listed particle: survivors to the next alive list at their
// rank among the slice's survivors (the flags' prefix sums), kills on top of the slice's dead
// stack in list order. Flags are cleared, so only listed entries are ever non-zero. A collision
// source's contacts go to its collision list at their rank among them (M21 21.56).
[shader("compute")]
[numthreads(64, 1, 1)]
void sparx_compact(uint3 tid : SV_DispatchThreadID, uniform SparxSimPush push)
{
    uint* work_prefix = sparx_buffer(push.work_prefix);
    uint t = sparx_thread(tid);
    if (t >= work_prefix[push.slices])
    {
        return;
    }
    uint s = sparx_slice_of(work_prefix, push.slices, t);
    uint i = t - work_prefix[s];
    uint base = s * push.capacity;
    uint* prefix = sparx_buffer(push.prefix);
    uint* flags = sparx_buffer(push.flags);
    uint rank = prefix[base + i] - prefix[base];
    uint slot = sparx_buffer(push.alive)[base + i];
    if (flags[base + i] != 0u)
    {
        sparx_buffer(push.next)[base + rank] = slot;
    }
    else
    {
        uint free = sparx_counter(push, s, SPARX_DEAD) - sparx_counter(push, s, SPARX_SPAWN_NOW);
        sparx_buffer(push.dead)[base + free + (i - rank)] = slot;
    }
    flags[base + i] = 0u;
    if ((sparx_record(push, s, SPARX_RECORD_FLAGS) & SPARX_COLLISIONS) != 0u)
    {
        uint* touched = sparx_buffer(push.collide_flags);
        uint* sums = sparx_buffer(push.collide_prefix);
        if (touched[base + i] != 0u)
        {
            sparx_buffer(push.collided)[base + sums[base + i] - sums[base]] = slot;
        }
        touched[base + i] = 0u;
    }
}

// `sparx_finalize`, one thread per slice: the counters after the step, and the slice's
// DrawIndirect arguments (no instances when it is hidden or empty).
[shader("compute")]
[numthreads(64, 1, 1)]
void sparx_finalize(uint3 tid : SV_DispatchThreadID, uniform SparxSimPush push)
{
    uint s = sparx_thread(tid);
    if (s >= push.slices)
    {
        return;
    }
    uint* counters = sparx_buffer(push.counters);
    uint* prefix = sparx_buffer(push.prefix);
    uint c = s * SPARX_COUNTER_WORDS;
    uint base = s * push.capacity;
    uint survivors = prefix[base + push.capacity] - prefix[base];
    uint spawn = counters[c + SPARX_SPAWN_NOW];
    uint kills = counters[c + SPARX_WORK_NOW] - survivors;
    counters[c + SPARX_ALIVE] = survivors;
    counters[c + SPARX_DEAD] = counters[c + SPARX_DEAD] - spawn + kills;
    counters[c + SPARX_SPAWNED] += spawn;
    counters[c + SPARX_KILLED] += kills;
    counters[c + SPARX_KILLED_NOW] = kills;
    uint* sums = sparx_buffer(push.collide_prefix);
    bool collisions = (sparx_record(push, s, SPARX_RECORD_FLAGS) & SPARX_COLLISIONS) != 0u;
    counters[c + SPARX_COLLIDED_NOW] = collisions ? sums[base + push.capacity] - sums[base] : 0u;
    bool drawn = (sparx_record(push, s, SPARX_RECORD_FLAGS) & (SPARX_ACTIVE | SPARX_VISIBLE)) == (SPARX_ACTIVE | SPARX_VISIBLE);
    uint* draws = sparx_buffer(push.draws);
    draws[s * 4u] = SPARX_VERTICES;
    draws[s * 4u + 1u] = drawn ? survivors : 0u;
    draws[s * 4u + 2u] = 0u;
    draws[s * 4u + 3u] = base;
}
