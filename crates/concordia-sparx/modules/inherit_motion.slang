// Adds a rigid body's velocity at each new particle's spawn point, `linear + angular × position`
// (the body's centre at the emitter's origin), to the velocity the stack wrote. No random draw:
// `linear` and `angular` come in through effect parameters (a debris burst's piece).
void inherit_motion(in InheritMotionReads r, inout InheritMotionWrites w, InheritMotionParams p, SparxCtx ctx)
{
    w.velocity = r.velocity + p.linear + cross(p.angular, r.position);
}
