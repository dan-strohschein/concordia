// Kills each particle once its age reaches its lifetime; it never revives one.
void kill_by_age(in KillByAgeReads r, inout KillByAgeWrites w, KillByAgeParams p, SparxCtx ctx)
{
    if (r.age >= r.lifetime)
    {
        w.alive = 0u;
    }
}
