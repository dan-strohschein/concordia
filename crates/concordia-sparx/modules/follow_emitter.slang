// Pulls each particle towards the emitter: its velocity becomes, by `strength`, the one that
// reaches `offset` (emitter space) this step, so a World ribbon traces the emitter's path (a
// projectile's tail). 1 locks it to the emitter; less lags behind (M21 21.56).
void follow_emitter(in FollowEmitterReads r, inout FollowEmitterWrites w, FollowEmitterParams p, SparxCtx ctx)
{
    float3 target = p.follow != 0u ? sparx_transform_point(ctx, p.offset) : p.offset;
    float3 reach = (target - r.position) / max(ctx.dt, 1e-4);
    w.velocity = lerp(r.velocity, reach, p.strength);
}
