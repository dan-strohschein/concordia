// Places each new particle at one point.
void spawn_point(in SpawnPointReads r, inout SpawnPointWrites w, SpawnPointParams p, SparxCtx ctx)
{
    w.position = p.location;
}
