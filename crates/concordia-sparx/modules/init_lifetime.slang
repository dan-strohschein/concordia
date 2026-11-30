// Gives each new particle a lifetime drawn uniformly between `shortest` and `longest`.
void init_lifetime(in InitLifetimeReads r, inout InitLifetimeWrites w, InitLifetimeParams p, SparxCtx ctx)
{
    w.lifetime = lerp(p.shortest, p.longest, sparx_random(ctx, 3u));
}
