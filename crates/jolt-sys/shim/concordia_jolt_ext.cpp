// Concordia's C API over Jolt Physics: init with counted allocations, a deterministic world,
// bodies, stepping, batched contact events, raycasts, state save/restore and virtual characters.

#include "concordia_jolt_ext.h"

#include <algorithm>
#include <cassert>
#include <cmath>
#include <cstring>
#include <atomic>
#include <map>
#include <mutex>
#include <string>
#include <unordered_set>
#include <vector>

#include <Jolt/Jolt.h>

#include <Jolt/Core/Factory.h>
#include <Jolt/Core/JobSystemThreadPool.h>
#include <Jolt/Core/Memory.h>
#include <Jolt/Core/TempAllocator.h>
#include <Jolt/Physics/Body/BodyCreationSettings.h>
#include <Jolt/Physics/Body/BodyFilter.h>
#include <Jolt/Physics/Character/CharacterVirtual.h>
#include <Jolt/Physics/Collision/CastResult.h>
#include <Jolt/Physics/Collision/CollideShape.h>
#include <Jolt/Physics/Collision/ShapeCast.h>
#include <Jolt/Physics/Collision/CollisionCollectorImpl.h>
#include <Jolt/Physics/Collision/ContactListener.h>
#include <Jolt/Physics/Collision/GroupFilter.h>
#include <Jolt/Physics/Collision/RayCast.h>
#include <Jolt/Physics/Collision/Shape/BoxShape.h>
#include <Jolt/Physics/Collision/Shape/CompoundShape.h>
#include <Jolt/Physics/Collision/Shape/DecoratedShape.h>
#include <Jolt/Physics/Collision/Shape/CapsuleShape.h>
#include <Jolt/Physics/Collision/Shape/ConvexHullShape.h>
#include <Jolt/Physics/Collision/Shape/MeshShape.h>
#include <Jolt/Physics/Collision/Shape/CylinderShape.h>
#include <Jolt/Physics/Collision/Shape/RotatedTranslatedShape.h>
#include <Jolt/Physics/Collision/Shape/SphereShape.h>
#include <Jolt/Physics/Collision/Shape/StaticCompoundShape.h>
#include <Jolt/Physics/PhysicsSystem.h>
#include <Jolt/Physics/SoftBody/SoftBodyCreationSettings.h>
#include <Jolt/Physics/SoftBody/SoftBodyMotionProperties.h>
#include <Jolt/Physics/SoftBody/SoftBodySharedSettings.h>
#include <Jolt/Physics/StateRecorderImpl.h>
#include <Jolt/RegisterTypes.h>

using namespace JPH;

namespace {

// ---- counted allocations -------------------------------------------------

std::atomic<int64_t> g_live{0};
AllocateFunction g_allocate = nullptr;
ReallocateFunction g_reallocate = nullptr;
FreeFunction g_free = nullptr;
AlignedAllocateFunction g_aligned_allocate = nullptr;
AlignedFreeFunction g_aligned_free = nullptr;

void* counted_allocate(size_t size) {
    void* block = g_allocate(size);
    if (block != nullptr) g_live.fetch_add(1, std::memory_order_relaxed);
    return block;
}

void* counted_reallocate(void* block, size_t old_size, size_t new_size) {
    void* moved = g_reallocate(block, old_size, new_size);
    if (block == nullptr && moved != nullptr) g_live.fetch_add(1, std::memory_order_relaxed);
    return moved;
}

void counted_free(void* block) {
    if (block != nullptr) g_live.fetch_sub(1, std::memory_order_relaxed);
    g_free(block);
}

void* counted_aligned_allocate(size_t size, size_t alignment) {
    void* block = g_aligned_allocate(size, alignment);
    if (block != nullptr) g_live.fetch_add(1, std::memory_order_relaxed);
    return block;
}

void counted_aligned_free(void* block) {
    if (block != nullptr) g_live.fetch_sub(1, std::memory_order_relaxed);
    g_aligned_free(block);
}

// ---- layers: object layer = user layer * 2 + moving bit --------------------

constexpr uint32_t kBroadNonMoving = 0;
constexpr uint32_t kBroadMoving = 1;

ObjectLayer object_layer(uint8_t layer, bool moving) {
    return static_cast<ObjectLayer>(layer * 2 + (moving ? 1 : 0));
}

uint8_t user_layer(ObjectLayer layer) { return static_cast<uint8_t>(layer / 2); }
bool is_moving(ObjectLayer layer) { return (layer & 1) != 0; }

class BroadPhaseLayers final : public BroadPhaseLayerInterface {
public:
    uint GetNumBroadPhaseLayers() const override { return 2; }
    BroadPhaseLayer GetBroadPhaseLayer(ObjectLayer layer) const override {
        return BroadPhaseLayer(is_moving(layer) ? kBroadMoving : kBroadNonMoving);
    }
#if defined(JPH_EXTERNAL_PROFILE) || defined(JPH_PROFILE_ENABLED)
    const char* GetBroadPhaseLayerName(BroadPhaseLayer layer) const override {
        return layer.GetValue() == kBroadMoving ? "moving" : "non-moving";
    }
#endif
};

class ObjectVsBroad final : public ObjectVsBroadPhaseLayerFilter {
public:
    bool ShouldCollide(ObjectLayer layer, BroadPhaseLayer broad) const override {
        return is_moving(layer) || broad.GetValue() == kBroadMoving;
    }
};

class LayerPairs final : public ObjectLayerPairFilter {
public:
    explicit LayerPairs(const uint16_t* collide) { std::copy(collide, collide + CJ_LAYERS, mCollide); }
    bool ShouldCollide(ObjectLayer a, ObjectLayer b) const override {
        if (!is_moving(a) && !is_moving(b)) return false;
        return (mCollide[user_layer(a)] >> user_layer(b)) & 1;
    }

private:
    uint16_t mCollide[CJ_LAYERS] = {};
};

class MaskFilter final : public ObjectLayerFilter {
public:
    explicit MaskFilter(uint16_t mask) : mMask(mask) {}
    bool ShouldCollide(ObjectLayer layer) const override { return (mMask >> user_layer(layer)) & 1; }

private:
    uint16_t mMask;
};

/// Per-object collision groups (M21 21.95): the group id holds the member bits and the sub-group
/// id the mask bits; two objects interact when either's mask has a bit of the other's member. An
/// ungrouped object's ids are all ones (Jolt's invalid group), so it interacts with every group.
class MaskGroups final : public GroupFilter {
public:
    bool CanCollide(const CollisionGroup& a, const CollisionGroup& b) const override {
        return (a.GetSubGroupID() & b.GetGroupID()) != 0 || (b.GetSubGroupID() & a.GetGroupID()) != 0;
    }
};

// ---- contact events: one begin/end per body pair, collected under a lock ----

class ContactLog final : public ContactListener {
public:
    /// Characters' inner bodies (changed only between steps; read during them).
    void AddInner(BodyID id) { mInner.insert(id.GetIndexAndSequenceNumber()); }
    void RemoveInner(BodyID id) { mInner.erase(id.GetIndexAndSequenceNumber()); }
    bool IsInner(BodyID id) const { return mInner.count(id.GetIndexAndSequenceNumber()) != 0; }

    /// Body pairs that never touch (collision exceptions; replaced only between steps).
    void SetIgnored(const uint32_t* pairs, size_t count) {
        mIgnored.clear();
        for (size_t i = 0; i < count; ++i) mIgnored.insert(Key(BodyID(pairs[2 * i]), BodyID(pairs[2 * i + 1])));
    }
    bool IsIgnored(BodyID a, BodyID b) const { return !mIgnored.empty() && mIgnored.count(Key(a, b)) != 0; }

    /// A character's inner body exists for sensors: every other pair with it is rejected, as is
    /// every ignored pair.
    ValidateResult OnContactValidate(const Body& b1, const Body& b2, RVec3Arg, const CollideShapeResult&) override {
        bool inner_vs_solid = (IsInner(b1.GetID()) && !b2.IsSensor()) || (IsInner(b2.GetID()) && !b1.IsSensor());
        return inner_vs_solid || IsIgnored(b1.GetID(), b2.GetID()) ? ValidateResult::RejectAllContactsForThisBodyPair
                                                                    : ValidateResult::AcceptAllContactsForThisBodyPair;
    }

    void OnContactAdded(const Body& b1, const Body& b2, const ContactManifold& m, ContactSettings&) override {
        float strength = 0.0f;
        Vec3 point = Vec3(m.GetWorldSpaceContactPointOn1(0));
        if (!b1.IsSensor() && !b2.IsSensor()) strength = Strength(b1, b2, m.mWorldSpaceNormal, point);
        std::lock_guard<std::mutex> lock(mMutex);
        auto key = Key(b1.GetID(), b2.GetID());
        Pair& pair = mPairs[key];
        if (pair.count++ == 0) {
            bool first = b1.GetID() < b2.GetID();
            pair.a = first ? b1.GetUserData() : b2.GetUserData();
            pair.b = first ? b2.GetUserData() : b1.GetUserData();
            pair.sensor = b1.IsSensor() || b2.IsSensor();
            CjContactEvent e{pair.a, pair.b, true, pair.sensor, strength, {}, {}};
            point.StoreFloat3(reinterpret_cast<Float3*>(e.point));
            // Jolt's normal points from b1 to b2; a is the body with the lower Jolt id.
            Vec3 normal = m.mWorldSpaceNormal.NormalizedOr(Vec3::sZero());
            if (!first) normal = -normal;
            normal.StoreFloat3(reinterpret_cast<Float3*>(e.normal));
            mEvents.push_back(e);
        }
    }

    /// Closing speed at `point` along `normal` (from b1 to b2) times the reduced mass: the
    /// impulse that stops the approach.
    static float Strength(const Body& b1, const Body& b2, Vec3 normal, Vec3 point) {
        auto inverse_mass = [](const Body& b) {
            return b.IsDynamic() ? b.GetMotionProperties()->GetInverseMass() : 0.0f;
        };
        float inv = inverse_mass(b1) + inverse_mass(b2);
        if (!(inv > 0.0f)) return 0.0f;
        Vec3 relative = b1.GetPointVelocity(RVec3(point)) - b2.GetPointVelocity(RVec3(point));
        float closing = relative.Dot(normal);
        return closing > 0.0f ? closing / inv : 0.0f;
    }

    void OnContactRemoved(const SubShapeIDPair& shapes) override {
        std::lock_guard<std::mutex> lock(mMutex);
        auto it = mPairs.find(Key(shapes.GetBody1ID(), shapes.GetBody2ID()));
        if (it == mPairs.end()) return;
        if (--it->second.count == 0) {
            mEvents.push_back({it->second.a, it->second.b, false, it->second.sensor, 0.0f, {}, {}});
            mPairs.erase(it);
        }
    }

    size_t Drain(CjContactEvent* out, size_t cap) {
        std::lock_guard<std::mutex> lock(mMutex);
        size_t n = std::min(cap, mEvents.size());
        std::copy(mEvents.begin(), mEvents.begin() + static_cast<std::ptrdiff_t>(n), out);
        mEvents.erase(mEvents.begin(), mEvents.begin() + static_cast<std::ptrdiff_t>(n));
        return n;
    }

    size_t Pending() {
        std::lock_guard<std::mutex> lock(mMutex);
        return mEvents.size();
    }

private:
    struct Pair {
        uint32_t count = 0;
        uint64_t a = 0;
        uint64_t b = 0;
        bool sensor = false;
    };
    static uint64_t Key(BodyID x, BodyID y) {
        uint32_t lo = std::min(x.GetIndexAndSequenceNumber(), y.GetIndexAndSequenceNumber());
        uint32_t hi = std::max(x.GetIndexAndSequenceNumber(), y.GetIndexAndSequenceNumber());
        return (static_cast<uint64_t>(lo) << 32) | hi;
    }
    std::unordered_set<uint32_t> mInner;
    std::unordered_set<uint64_t> mIgnored;
    std::mutex mMutex;
    std::map<uint64_t, Pair> mPairs;
    std::vector<CjContactEvent> mEvents;
};

Vec3 vec3(const float v[3]) { return Vec3(v[0], v[1], v[2]); }
Quat quat(const float q[4]) { return Quat(q[0], q[1], q[2], q[3]).Normalized(); }

void store(Vec3Arg v, float out[3]) {
    out[0] = v.GetX();
    out[1] = v.GetY();
    out[2] = v.GetZ();
}

void store(QuatArg q, float out[4]) {
    out[0] = q.GetX();
    out[1] = q.GetY();
    out[2] = q.GetZ();
    out[3] = q.GetW();
}

bool positive(float x) { return x > 0.0f && x < 1.0e6f; }

/// The convex hull of points [begin, end) (3 floats each), or null if they have none.
RefConst<Shape> make_hull(const float* points, uint32_t begin, uint32_t end) {
    if (points == nullptr || end < begin + 4) return nullptr;
    Array<Vec3> cloud;
    cloud.reserve(end - begin);
    for (uint32_t i = begin; i < end; ++i) {
        const float* p = points + 3 * size_t(i);
        if (!(std::abs(p[0]) < 1.0e6f && std::abs(p[1]) < 1.0e6f && std::abs(p[2]) < 1.0e6f)) return nullptr;
        cloud.push_back(Vec3(p[0], p[1], p[2]));
    }
    ConvexHullShapeSettings settings(cloud, cDefaultConvexRadius);
    ShapeSettings::ShapeResult result = settings.Create();
    // A flat or collinear cloud makes a hull with no volume (and no mass): not a solid.
    if (result.HasError() || !(result.Get()->GetVolume() > 1.0e-9f)) return nullptr;
    return result.Get();
}

/// A static compound of the hulls `part_ends` splits `points` into, or null if any is invalid.
RefConst<Shape> make_compound(const CjBodyDesc& d) {
    if (d.part_ends == nullptr || d.part_count == 0) return nullptr;
    StaticCompoundShapeSettings settings;
    uint32_t begin = 0;
    for (uint32_t i = 0; i < d.part_count; ++i) {
        uint32_t end = d.part_ends[i];
        if (end > d.point_count) return nullptr;
        RefConst<Shape> part = make_hull(d.points, begin, end);
        if (part == nullptr) return nullptr;
        settings.AddShape(Vec3::sZero(), Quat::sIdentity(), part);
        begin = end;
    }
    ShapeSettings::ShapeResult result = settings.Create();
    if (result.HasError()) return nullptr;
    return result.Get();
}

/// A triangle mesh (`points` vertices, `part_ends` indices). Its input is validated once, by
/// concordia-physics (`check_triangle_mesh`); the shim only asserts it in debug builds.
RefConst<Shape> make_mesh(const CjBodyDesc& d) {
    if (d.points == nullptr || d.part_ends == nullptr) return nullptr;
    assert(d.part_count > 0 && d.part_count % 3 == 0);
    VertexList vertices;
    vertices.reserve(d.point_count);
    for (uint32_t i = 0; i < d.point_count; ++i) {
        const float* p = d.points + 3 * size_t(i);
        assert(std::isfinite(p[0]) && std::isfinite(p[1]) && std::isfinite(p[2]));
        vertices.push_back(Float3(p[0], p[1], p[2]));
    }
    IndexedTriangleList triangles;
    triangles.reserve(d.part_count / 3);
    for (uint32_t i = 0; i < d.part_count; i += 3) {
        const uint32_t* t = d.part_ends + i;
        assert(t[0] < d.point_count && t[1] < d.point_count && t[2] < d.point_count);
        triangles.push_back(IndexedTriangle(t[0], t[1], t[2]));
    }
    MeshShapeSettings settings(std::move(vertices), std::move(triangles));
    ShapeSettings::ShapeResult result = settings.Create();
    if (result.HasError()) return nullptr;
    return result.Get();
}

/// A box, sphere, capsule or cylinder with these dims (as in CjBodyDesc), or null.
RefConst<Shape> make_primitive(CjShapeKind kind, const float dims[3]) {
    switch (kind) {
        case CJ_SHAPE_BOX:
            if (!positive(dims[0]) || !positive(dims[1]) || !positive(dims[2])) return nullptr;
            return new BoxShape(vec3(dims), std::min({0.05f, dims[0], dims[1], dims[2]}) * 0.5f);
        case CJ_SHAPE_SPHERE:
            if (!positive(dims[0])) return nullptr;
            return new SphereShape(dims[0]);
        case CJ_SHAPE_CAPSULE:
            if (!positive(dims[0]) || !positive(dims[1])) return nullptr;
            return new CapsuleShape(dims[0], dims[1]);
        case CJ_SHAPE_CYLINDER:
            if (!positive(dims[0]) || !positive(dims[1])) return nullptr;
            return new CylinderShape(dims[0], dims[1], std::min(0.05f, std::min(dims[0], dims[1])) * 0.5f);
        default:
            return nullptr;
    }
}

/// A shape's rotation in body space: identity when unset (all zero) or not finite.
Quat shape_rotation(const float q[4]) {
    Vec4 v(q[0], q[1], q[2], q[3]);
    float len = v.Length();
    if (!std::isfinite(len) || len < 1e-6f) return Quat::sIdentity();
    return Quat(v / len);
}

RefConst<Shape> make_shape(const CjBodyDesc& d) {
    RefConst<Shape> base;
    switch (d.shape) {
        case CJ_SHAPE_BOX:
        case CJ_SHAPE_SPHERE:
        case CJ_SHAPE_CAPSULE:
        case CJ_SHAPE_CYLINDER:
            base = make_primitive(d.shape, d.dims);
            if (base == nullptr) return nullptr;
            break;
        case CJ_SHAPE_CONVEX_HULL:
            base = make_hull(d.points, 0, d.point_count);
            if (base == nullptr) return nullptr;
            break;
        case CJ_SHAPE_COMPOUND:
            base = make_compound(d);
            if (base == nullptr) return nullptr;
            break;
        case CJ_SHAPE_MESH:
            assert(d.motion != CJ_MOTION_DYNAMIC);
            base = make_mesh(d);
            if (base == nullptr) return nullptr;
            break;
        default:
            return nullptr;
    }
    Vec3 offset = vec3(d.offset);
    Quat turn = shape_rotation(d.offset_rotation);
    if (offset.IsNearZero() && turn.IsClose(Quat::sIdentity())) return base;
    return new RotatedTranslatedShape(offset, turn, base);
}

EMotionType motion(CjMotion m) {
    switch (m) {
        case CJ_MOTION_KINEMATIC: return EMotionType::Kinematic;
        case CJ_MOTION_DYNAMIC: return EMotionType::Dynamic;
        default: return EMotionType::Static;
    }
}

}  // namespace

/// Skips characters' inner bodies (they exist for sensors only) and sensors (trigger volumes, not
/// surfaces) in queries.
class NotInner final : public BodyFilter {
public:
    explicit NotInner(const ContactLog& contacts, BodyID self = BodyID(), CollisionGroup group = {})
        : mContacts(contacts), mSelf(self), mGroup(std::move(group)) {}
    bool ShouldCollide(const BodyID& id) const override {
        return !mContacts.IsInner(id) && (mSelf.IsInvalid() || !mContacts.IsIgnored(mSelf, id));
    }
    bool ShouldCollideLocked(const Body& body) const override {
        return !body.IsSensor() && mGroup.CanCollide(body.GetCollisionGroup());
    }

private:
    const ContactLog& mContacts;
    BodyID mSelf;
    CollisionGroup mGroup;  // the mover's groups (a character's)
};

/// What a scene query sees (CjQueryFilter): body kinds, member groups (an ungrouped body's group
/// id is all ones, so it is in every group), and user ids it never hits.
class QueryBodies final : public BodyFilter {
public:
    QueryBodies(const ContactLog& contacts, const CjQueryFilter& filter) : mContacts(contacts), mFilter(filter) {}
    bool ShouldCollide(const BodyID& id) const override { return mFilter.characters || !mContacts.IsInner(id); }
    bool ShouldCollideLocked(const Body& body) const override {
        bool kind = mContacts.IsInner(body.GetID()) ? mFilter.characters
                    : body.IsSensor()               ? mFilter.sensors
                                                    : mFilter.solids;
        bool grouped = (body.GetCollisionGroup().GetGroupID() & mFilter.groups) != 0;
        return kind && grouped && !Ignored(body.GetUserData());
    }

private:
    bool Ignored(uint64_t user) const {
        if (mFilter.ignore == nullptr) return false;
        return std::binary_search(mFilter.ignore, mFilter.ignore + mFilter.ignore_count, user);
    }

    const ContactLog& mContacts;
    const CjQueryFilter& mFilter;
};

struct CjWorld {
    BroadPhaseLayers broad;
    ObjectVsBroad object_vs_broad;
    LayerPairs pairs;
    Ref<MaskGroups> groups = new MaskGroups();
    ContactLog contacts;
    TempAllocatorImpl temp{16 * 1024 * 1024};
    JobSystemThreadPool jobs;
    PhysicsSystem system;

    explicit CjWorld(const CjWorldDesc& d)
        : pairs(d.collide), jobs(cMaxPhysicsJobs, cMaxPhysicsBarriers, static_cast<int>(d.threads) - 1) {
        system.Init(d.max_bodies, 0, d.max_bodies, d.max_bodies, broad, object_vs_broad, pairs);
        system.SetGravity(vec3(d.gravity));
        system.SetContactListener(&contacts);
    }
};

struct CjCharacter {
    Ref<CharacterVirtual> inner;
    CjWorld* world;
    CollisionGroup group;
    uint8_t layer;
    float step_height;
    float cos_max_slope;
    bool launched = false; /* rising from a launch: not held to the ground until it falls */
    enum class Ground : uint8_t { Found, Yes, No };
    Ground told = Ground::Found; /* corrected: what the next move takes the ground to be */
};

namespace {

/// What a character collides with: never other characters' inner bodies, nor bodies it ignores.
struct CharacterFilters {
    ObjectLayer layer;
    DefaultBroadPhaseLayerFilter broad;
    DefaultObjectLayerFilter objects;
    NotInner bodies;

    CharacterFilters(CjWorld& world, const CjCharacter& c)
        : layer(object_layer(c.layer, true)),
          broad(world.object_vs_broad, layer),
          objects(world.pairs, layer),
          bodies(world.contacts, c.inner->GetInnerBodyID(), c.group) {}
};

/// Copies `data` into `out` if it fits; returns its size.
size_t copy_out(const std::string& data, uint8_t* out, size_t cap) {
    if (out != nullptr && cap >= data.size()) std::copy(data.begin(), data.end(), out);
    return data.size();
}

constexpr uint8_t LAUNCHED = 1;
constexpr uint8_t TOLD_SHIFT = 1;
constexpr uint8_t MAX_FLAGS = LAUNCHED | static_cast<uint8_t>(CjCharacter::Ground::No) << TOLD_SHIFT;

/// A character's saved state: Jolt's, then the launch flag and the told ground as one byte.
std::string character_bytes(const CjCharacter& c) {
    StateRecorderImpl recorder;
    c.inner->SaveState(recorder);
    const auto told = static_cast<uint8_t>(static_cast<uint8_t>(c.told) << TOLD_SHIFT);
    recorder.Write(static_cast<uint8_t>((c.launched ? LAUNCHED : 0) | told));
    return recorder.GetData();
}

/// Reads character_bytes back (the bytes must be well formed).
void read_character(CjCharacter& c, const std::string& data) {
    StateRecorderImpl recorder;
    recorder.WriteBytes(data.data(), data.size());
    c.inner->RestoreState(recorder);
    uint8_t flags = 0;
    recorder.Read(flags);
    c.launched = (flags & LAUNCHED) != 0;
    c.told = static_cast<CjCharacter::Ground>(flags >> TOLD_SHIFT);
}

/// Whether `data` has character_bytes' layout: a fixed head ending in a contact count, that many
/// contacts, and the flags. Jolt trusts the count, so a wrong one must never reach it.
bool character_bytes_fit(const CjCharacter& c, const std::string& data) {
    StateRecorderImpl one;
    CharacterContact{}.SaveState(one);
    const size_t contact = one.GetData().size();
    const auto& active = c.inner->GetActiveContacts();
    const auto saved = std::count_if(active.begin(), active.end(), [](const auto& a) { return a.mHadCollision; });
    const size_t fixed = character_bytes(c).size() - static_cast<size_t>(saved) * contact;
    if (data.size() < fixed || (data.size() - fixed) % contact != 0) return false;
    uint32 count = 0;
    std::memcpy(&count, data.data() + fixed - 1 - sizeof(count), sizeof(count));
    return count == (data.size() - fixed) / contact && count <= c.inner->GetMaxNumHits() &&
           static_cast<uint8_t>(data.back()) <= MAX_FLAGS;
}

/// Whether a just-read character can be moved: finite, and its contacts' flags are real booleans
/// (looked at as bytes, since any other value in a bool is undefined).
bool character_is_sound(const CharacterVirtual& c) {
    auto is_bool = [](const bool& flag) { return *reinterpret_cast<const uint8_t*>(&flag) <= 1; };
    for (const CharacterContact& contact : c.GetActiveContacts())
        if (!is_bool(contact.mIsSensorB) || !is_bool(contact.mHadCollision) || !is_bool(contact.mWasDiscarded) ||
            !is_bool(contact.mCanPushCharacter) || !contact.mHadCollision)
            return false;
    // A NaN or infinite component makes the sum of squares non-finite.
    return std::isfinite(Vec3(c.GetPosition()).LengthSq()) && std::isfinite(c.GetLinearVelocity().LengthSq()) &&
           c.GetRotation().IsNormalized();
}

/// One hit per body (the nearest), sorted by fraction then user id, copied into `out`.
size_t emit_hits(std::vector<CjRayHit>& hits, CjRayHit* out, size_t cap) {
    std::map<uint64_t, CjRayHit> nearest;
    for (const CjRayHit& h : hits) {
        auto [at, fresh] = nearest.emplace(h.user, h);
        if (!fresh && h.fraction < at->second.fraction) at->second = h;
    }
    hits.clear();
    for (const auto& entry : nearest) hits.push_back(entry.second);
    std::sort(hits.begin(), hits.end(), [](const CjRayHit& a, const CjRayHit& b) {
        return a.fraction != b.fraction ? a.fraction < b.fraction : a.user < b.user;
    });
    if (out != nullptr) std::copy_n(hits.begin(), std::min(cap, hits.size()), out);
    return hits.size();
}

/// A hit on `body_id` at `point` with `normal`, or false if the body is gone.
bool make_hit(CjWorld* world, const BodyID& body_id, float fraction, Vec3Arg point, Vec3Arg normal, CjRayHit& out) {
    BodyLockRead lock(world->system.GetBodyLockInterface(), body_id);
    if (!lock.Succeeded()) return false;
    out.user = lock.GetBody().GetUserData();
    out.fraction = fraction;
    store(point, out.point);
    store(normal, out.normal);
    return true;
}

/// The surface normal of a ray hit.
Vec3 ray_normal(CjWorld* world, const RayCastResult& hit, RVec3Arg point) {
    BodyLockRead lock(world->system.GetBodyLockInterface(), hit.mBodyID);
    if (!lock.Succeeded()) return Vec3::sZero();
    return lock.GetBody().GetWorldSpaceSurfaceNormal(hit.mSubShapeID2, point);
}

/// The Jolt collision group of `g` in `world` (no filter when ungrouped).
CollisionGroup collision_group(const CjWorld& world, const CjGroups& g) {
    return g.grouped ? CollisionGroup(world.groups, g.member, g.mask) : CollisionGroup();
}

/// Whether `v` is finite and under 1e6 on every axis.
bool finite3(const float v[3]) {
    return std::abs(v[0]) < 1.0e6f && std::abs(v[1]) < 1.0e6f && std::abs(v[2]) < 1.0e6f;
}

/// The query's shape, or null if it is invalid.
RefConst<Shape> query_shape(const CjQueryShape& q) {
    if (!finite3(q.position)) return nullptr;
    return make_primitive(q.kind, q.dims);
}

}  // namespace

extern "C" {

void concordia_jolt_version(uint32_t* major, uint32_t* minor, uint32_t* patch) {
    if (major) *major = JPH_VERSION_MAJOR;
    if (minor) *minor = JPH_VERSION_MINOR;
    if (patch) *patch = JPH_VERSION_PATCH;
}

bool concordia_jolt_init(void) {
    static std::once_flag once;
    std::call_once(once, [] {
        RegisterDefaultAllocator();
        g_allocate = Allocate;
        g_reallocate = Reallocate;
        g_free = Free;
        g_aligned_allocate = AlignedAllocate;
        g_aligned_free = AlignedFree;
        Allocate = counted_allocate;
        Reallocate = counted_reallocate;
        Free = counted_free;
        AlignedAllocate = counted_aligned_allocate;
        AlignedFree = counted_aligned_free;
        Factory::sInstance = new Factory();
        RegisterTypes();
    });
    return Factory::sInstance != nullptr;
}

int64_t concordia_jolt_live_allocations(void) { return g_live.load(std::memory_order_relaxed); }

CjWorld* cj_world_create(const CjWorldDesc* desc) {
    if (desc == nullptr || desc->max_bodies == 0 || desc->max_bodies > 65536 || desc->threads == 0 ||
        desc->threads > 64 || !concordia_jolt_init())
        return nullptr;
    return new CjWorld(*desc);
}

void cj_world_destroy(CjWorld* world) { delete world; }

uint32_t cj_body_add(CjWorld* world, const CjBodyDesc* d) {
    if (world == nullptr || d == nullptr || d->layer >= CJ_LAYERS) return CJ_NO_BODY;
    RefConst<Shape> shape = make_shape(*d);
    if (shape == nullptr) return CJ_NO_BODY;
    bool moving = d->motion != CJ_MOTION_STATIC;
    BodyCreationSettings s(shape, vec3(d->position), quat(d->rotation), motion(d->motion),
                           object_layer(d->layer, moving));
    s.mUserData = d->user;
    s.mCollisionGroup = collision_group(*world, d->groups);
    s.mIsSensor = d->sensor;
    s.mCollideKinematicVsNonDynamic = d->sensor;
    s.mMotionQuality = d->ccd ? EMotionQuality::LinearCast : EMotionQuality::Discrete;
    s.mFriction = d->friction;
    s.mRestitution = d->restitution;
    s.mLinearDamping = d->linear_damping;
    s.mAngularDamping = d->angular_damping;
    s.mGravityFactor = d->gravity_scale;
    s.mLinearVelocity = vec3(d->linear_velocity);
    s.mAngularVelocity = vec3(d->angular_velocity);
    bool inertia = d->inertia[0] > 0.0f || d->inertia[1] > 0.0f || d->inertia[2] > 0.0f;
    if (inertia && d->motion == CJ_MOTION_DYNAMIC) {
        // Given moments replace the shape's on their axes (Unreal's inertia tensor override).
        MassProperties mp = shape->GetMassProperties();
        if (d->mass > 0.0f) mp.ScaleToMass(d->mass);
        for (int i = 0; i < 3; ++i)
            if (d->inertia[i] > 0.0f) mp.mInertia(i, i) = d->inertia[i];
        s.mOverrideMassProperties = EOverrideMassProperties::MassAndInertiaProvided;
        s.mMassPropertiesOverride = mp;
    } else if (d->mass > 0.0f) {
        s.mOverrideMassProperties = EOverrideMassProperties::CalculateInertia;
        s.mMassPropertiesOverride.mMass = d->mass;
    }
    // Locked axes (Unreal's Lock Rotation / DOF constraints, Jolt's allowed DOFs).
    uint8_t locked = d->locked_dofs & 0x3f;
    if (locked != 0 && locked != 0x3f) s.mAllowedDOFs = EAllowedDOFs(0x3f & ~locked);
    EActivation activation = moving ? EActivation::Activate : EActivation::DontActivate;
    BodyID id = world->system.GetBodyInterface().CreateAndAddBody(s, activation);
    return id.IsInvalid() ? CJ_NO_BODY : id.GetIndexAndSequenceNumber();
}

void cj_body_remove(CjWorld* world, uint32_t body) {
    if (world == nullptr || body == CJ_NO_BODY) return;
    BodyInterface& bodies = world->system.GetBodyInterface();
    BodyID id(body);
    if (!bodies.IsAdded(id)) return;
    // Bodies resting on it wake, as Unreal's and Godot's do (M21 21.41: a rebuilt collider).
    AABox around = bodies.GetTransformedShape(id).GetWorldSpaceBounds();
    around.ExpandBy(Vec3::sReplicate(0.1f));
    bodies.RemoveBody(id);
    bodies.DestroyBody(id);
    bodies.ActivateBodiesInAABox(around, {}, {});
}

bool cj_body_state(CjWorld* world, uint32_t body, CjBodyState* out) {
    if (world == nullptr || out == nullptr || body == CJ_NO_BODY) return false;
    BodyInterface& bodies = world->system.GetBodyInterface();
    BodyID id(body);
    if (!bodies.IsAdded(id)) return false;
    RVec3 position;
    Quat rotation;
    bodies.GetPositionAndRotation(id, position, rotation);
    store(Vec3(position), out->position);
    store(rotation, out->rotation);
    store(bodies.GetLinearVelocity(id), out->linear_velocity);
    store(bodies.GetAngularVelocity(id), out->angular_velocity);
    out->active = bodies.IsActive(id);
    return true;
}

void cj_body_move_kinematic(CjWorld* world, uint32_t body, const float position[3], const float rotation[4], float dt) {
    if (world == nullptr || body == CJ_NO_BODY || !(dt > 0.0f)) return;
    world->system.GetBodyInterface().MoveKinematic(BodyID(body), vec3(position), quat(rotation), dt);
}

void cj_body_add_impulse(CjWorld* world, uint32_t body, const float linear[3], const float angular[3]) {
    if (world == nullptr || body == CJ_NO_BODY || linear == nullptr || angular == nullptr) return;
    for (int i = 0; i < 3; ++i)
        if (!std::isfinite(linear[i]) || !std::isfinite(angular[i])) return;
    BodyInterface& bodies = world->system.GetBodyInterface();
    if (bodies.GetMotionType(BodyID(body)) != EMotionType::Dynamic) return;
    bodies.AddImpulse(BodyID(body), vec3(linear));
    bodies.AddAngularImpulse(BodyID(body), vec3(angular));
}

void cj_body_set_velocity(CjWorld* world, uint32_t body, const float linear[3], const float angular[3]) {
    if (world == nullptr || body == CJ_NO_BODY || linear == nullptr || angular == nullptr) return;
    for (int i = 0; i < 3; ++i)
        if (!std::isfinite(linear[i]) || !std::isfinite(angular[i])) return;
    world->system.GetBodyInterface().SetLinearAndAngularVelocity(BodyID(body), vec3(linear), vec3(angular));
}

void cj_world_optimize(CjWorld* world) {
    if (world != nullptr) world->system.OptimizeBroadPhase();
}

void cj_world_set_ignored(CjWorld* world, const uint32_t* pairs, size_t count) {
    if (world == nullptr || (pairs == nullptr && count != 0)) return;
    world->contacts.SetIgnored(pairs, count);
}

void cj_body_set_active(CjWorld* world, uint32_t body, bool active) {
    if (world == nullptr || body == CJ_NO_BODY) return;
    BodyInterface& bodies = world->system.GetBodyInterface();
    if (active)
        bodies.ActivateBody(BodyID(body));
    else
        bodies.DeactivateBody(BodyID(body));
}

void cj_body_teleport(CjWorld* world, uint32_t body, const float position[3], const float rotation[4], bool reset_velocity) {
    if (world == nullptr || body == CJ_NO_BODY || position == nullptr || rotation == nullptr) return;
    for (int i = 0; i < 3; ++i)
        if (!std::isfinite(position[i])) return;
    for (int i = 0; i < 4; ++i)
        if (!std::isfinite(rotation[i])) return;
    Quat q = quat(rotation);
    if (!(q.LengthSq() > 0.0f)) return;
    BodyInterface& bodies = world->system.GetBodyInterface();
    bodies.SetPositionAndRotation(BodyID(body), vec3(position), q, EActivation::Activate);
    if (reset_velocity && bodies.GetMotionType(BodyID(body)) != EMotionType::Static)
        bodies.SetLinearAndAngularVelocity(BodyID(body), Vec3::sZero(), Vec3::sZero());
}

uint32_t cj_world_step(CjWorld* world, float dt, int32_t collision_steps) {
    if (world == nullptr || !(dt > 0.0f) || collision_steps < 1) return 0xffffffffu;
    return static_cast<uint32_t>(world->system.Update(dt, collision_steps, &world->temp, &world->jobs));
}

size_t cj_world_drain_events(CjWorld* world, CjContactEvent* out, size_t cap) {
    if (world == nullptr || out == nullptr) return 0;
    return world->contacts.Drain(out, cap);
}

size_t cj_world_pending_events(CjWorld* world) { return world == nullptr ? 0 : world->contacts.Pending(); }

size_t cj_convex_hull_triangles(const float* points, uint32_t count, float* out, size_t cap) {
    RefConst<Shape> hull = make_hull(points, 0, count);
    if (hull == nullptr) return 0;
    Shape::GetTrianglesContext context;
    // Jolt keeps a hull around its centre of mass and places triangles relative to it.
    hull->GetTrianglesStart(context, AABox::sBiggest(), hull->GetCenterOfMass(), Quat::sIdentity(), Vec3::sOne());
    std::vector<Float3> corners(3 * Shape::cGetTrianglesMinTrianglesRequested);
    size_t total = 0;
    for (;;) {
        int n = hull->GetTrianglesNext(context, Shape::cGetTrianglesMinTrianglesRequested, corners.data());
        if (n <= 0) break;
        for (int t = 0; t < n; ++t, ++total) {
            if (out == nullptr || total >= cap) continue;
            for (int k = 0; k < 3; ++k) {
                const Float3& c = corners[3 * size_t(t) + k];
                float* o = out + 9 * total + 3 * k;
                o[0] = c.x;
                o[1] = c.y;
                o[2] = c.z;
            }
        }
    }
    return total;
}

namespace {
bool finite(float x) { return std::abs(x) < 1.0e9f; }
}  // namespace

uint32_t cj_soft_body_add(CjWorld* world, const CjSoftBodyDesc* d) {
    if (world == nullptr || d == nullptr || d->vertex_count == 0 || d->positions == nullptr ||
        d->inv_masses == nullptr || d->faces == nullptr || d->face_count == 0 || d->iterations == 0)
        return CJ_NO_BODY;
    if (!finite(d->compliance) || d->compliance < 0.0f || !finite(d->shear_compliance) ||
        d->shear_compliance < 0.0f || !finite(d->bend_compliance) || !finite(d->gravity_factor))
        return CJ_NO_BODY;
    Ref<SoftBodySharedSettings> shared = new SoftBodySharedSettings;
    for (uint32_t i = 0; i < d->vertex_count; ++i) {
        const float* p = d->positions + 3 * size_t(i);
        float inv = d->inv_masses[i];
        if (!finite(p[0]) || !finite(p[1]) || !finite(p[2]) || !(inv >= 0.0f) || !finite(inv)) return CJ_NO_BODY;
        shared->mVertices.push_back(SoftBodySharedSettings::Vertex(Float3(p[0], p[1], p[2]), Float3(0, 0, 0), inv));
    }
    for (uint32_t f = 0; f < d->face_count; ++f) {
        const uint32_t* v = d->faces + 3 * size_t(f);
        if (v[0] >= d->vertex_count || v[1] >= d->vertex_count || v[2] >= d->vertex_count) return CJ_NO_BODY;
        if (v[0] == v[1] || v[1] == v[2] || v[0] == v[2]) return CJ_NO_BODY;  // degenerate
        shared->AddFace(SoftBodySharedSettings::Face(v[0], v[1], v[2]));
    }
    float bend = d->bend_compliance < 0.0f ? FLT_MAX : d->bend_compliance;
    SoftBodySharedSettings::VertexAttributes attributes(d->compliance, d->shear_compliance, bend);
    shared->CreateConstraints(&attributes, 1, d->bend_compliance < 0.0f ? SoftBodySharedSettings::EBendType::None
                                                                     : SoftBodySharedSettings::EBendType::Distance);
    shared->Optimize();
    SoftBodyCreationSettings settings(shared, RVec3::sZero(), Quat::sIdentity(), object_layer(0, true));
    settings.mNumIterations = d->iterations;
    settings.mGravityFactor = d->gravity_factor;
    BodyID id = world->system.GetBodyInterface().CreateAndAddSoftBody(settings, EActivation::Activate);
    return id.IsInvalid() ? CJ_NO_BODY : id.GetIndexAndSequenceNumber();
}

size_t cj_soft_body_positions(CjWorld* world, uint32_t body, float* out, size_t cap) {
    if (world == nullptr || body == CJ_NO_BODY) return 0;
    BodyLockRead lock(world->system.GetBodyLockInterface(), BodyID(body));
    if (!lock.Succeeded() || !lock.GetBody().IsSoftBody()) return 0;
    const Body& b = lock.GetBody();
    const auto* motion = static_cast<const SoftBodyMotionProperties*>(b.GetMotionProperties());
    RMat44 com = b.GetCenterOfMassTransform();
    const auto& vertices = motion->GetVertices();
    for (size_t i = 0; out != nullptr && i < vertices.size() && i < cap; ++i) {
        Vec3 p = Vec3(com * vertices[i].mPosition);
        out[3 * i] = p.GetX();
        out[3 * i + 1] = p.GetY();
        out[3 * i + 2] = p.GetZ();
    }
    return vertices.size();
}

size_t cj_cast_ray(CjWorld* world, const float origin[3], const float dir_len[3], const CjQueryFilter* filter, bool all, CjRayHit* out, size_t cap) {
    if (world == nullptr || origin == nullptr || dir_len == nullptr || filter == nullptr) return 0;
    if (!finite3(origin) || !finite3(dir_len)) return 0;
    RRayCast ray{vec3(origin), vec3(dir_len)};
    MaskFilter layers(filter->layer_mask);
    QueryBodies bodies(world->contacts, *filter);
    std::vector<CjRayHit> hits;
    auto keep = [&](const RayCastResult& hit) {
        RVec3 point = ray.GetPointOnRay(hit.mFraction);
        CjRayHit h{};
        if (make_hit(world, hit.mBodyID, hit.mFraction, Vec3(point), ray_normal(world, hit, point), h)) hits.push_back(h);
    };
    const NarrowPhaseQuery& query = world->system.GetNarrowPhaseQuery();
    if (all) {
        AllHitCollisionCollector<CastRayCollector> collector;
        query.CastRay(ray, RayCastSettings(), collector, {}, layers, bodies);
        for (const RayCastResult& hit : collector.mHits) keep(hit);
    } else {
        RayCastResult hit;
        if (query.CastRay(ray, hit, {}, layers, bodies)) keep(hit);
    }
    return emit_hits(hits, out, cap);
}

size_t cj_cast_shape(CjWorld* world, const CjQueryShape* q, const float dir_len[3], const CjQueryFilter* filter, bool all, CjRayHit* out, size_t cap) {
    if (world == nullptr || q == nullptr || dir_len == nullptr || filter == nullptr || !finite3(dir_len)) return 0;
    RefConst<Shape> shape = query_shape(*q);
    if (shape == nullptr) return 0;
    Vec3 direction = vec3(dir_len);
    RShapeCast cast(shape, Vec3::sOne(), RMat44::sRotationTranslation(quat(q->rotation), vec3(q->position)), direction);
    ShapeCastSettings settings;
    settings.mReturnDeepestPoint = true;
    // A sweep starting inside a body hits it at 0 whichever way it moves (Unreal's bStartPenetrating).
    settings.mBackFaceModeConvex = EBackFaceMode::CollideWithBackFaces;
    MaskFilter layers(filter->layer_mask);
    QueryBodies bodies(world->contacts, *filter);
    std::vector<CjRayHit> hits;
    auto keep = [&](const ShapeCastResult& hit) {
        Vec3 axis = hit.mPenetrationAxis;
        Vec3 normal = axis.IsNearZero() ? -direction.NormalizedOr(Vec3::sAxisY()) : -axis.Normalized();
        CjRayHit h{};
        if (make_hit(world, hit.mBodyID2, hit.mFraction, Vec3(hit.mContactPointOn2), normal, h)) hits.push_back(h);
    };
    const NarrowPhaseQuery& query = world->system.GetNarrowPhaseQuery();
    if (all) {
        AllHitCollisionCollector<CastShapeCollector> collector;
        query.CastShape(cast, settings, RVec3::sZero(), collector, {}, layers, bodies);
        for (const ShapeCastResult& hit : collector.mHits) keep(hit);
    } else {
        ClosestHitCollisionCollector<CastShapeCollector> collector;
        query.CastShape(cast, settings, RVec3::sZero(), collector, {}, layers, bodies);
        if (collector.HadHit()) keep(collector.mHit);
    }
    return emit_hits(hits, out, cap);
}

size_t cj_collide_shape(CjWorld* world, const CjQueryShape* q, const CjQueryFilter* filter, uint64_t* out, size_t cap) {
    if (world == nullptr || q == nullptr || filter == nullptr) return 0;
    RefConst<Shape> shape = query_shape(*q);
    if (shape == nullptr) return 0;
    CollideShapeSettings settings;
    AllHitCollisionCollector<CollideShapeCollector> collector;
    MaskFilter layers(filter->layer_mask);
    QueryBodies bodies(world->contacts, *filter);
    RMat44 pose = RMat44::sRotationTranslation(quat(q->rotation), vec3(q->position));
    world->system.GetNarrowPhaseQuery().CollideShape(shape, Vec3::sOne(), pose, settings, RVec3::sZero(), collector, {}, layers, bodies);
    std::vector<uint64_t> users;
    for (const CollideShapeResult& hit : collector.mHits) {
        BodyLockRead lock(world->system.GetBodyLockInterface(), hit.mBodyID2);
        if (lock.Succeeded()) users.push_back(lock.GetBody().GetUserData());
    }
    std::sort(users.begin(), users.end());
    users.erase(std::unique(users.begin(), users.end()), users.end());
    if (out != nullptr) std::copy_n(users.begin(), std::min(cap, users.size()), out);
    return users.size();
}

// The top-level part of `shape` that `id` names: a compound's child index, else 0 (decorators
// such as rotated-translated shapes pass sub-shape ids through unchanged).
static uint32_t shape_part(const Shape* shape, const SubShapeID& id) {
    while (shape != nullptr) {
        if (shape->GetType() == EShapeType::Compound) {
            SubShapeID rest;
            return static_cast<const CompoundShape*>(shape)->GetSubShapeIndexFromID(id, rest);
        }
        if (shape->GetType() != EShapeType::Decorated) return 0;
        shape = static_cast<const DecoratedShape*>(shape)->GetInnerShape();
    }
    return 0;
}

size_t cj_collide_body(CjWorld* world, uint32_t body, const CjQueryFilter* filter, CjBodyOverlap* out, size_t cap) {
    if (world == nullptr || filter == nullptr || body == CJ_NO_BODY) return 0;
    RefConst<Shape> shape;
    RMat44 pose;
    uint64_t self = 0;
    CollisionGroup group;
    {
        BodyLockRead lock(world->system.GetBodyLockInterface(), BodyID(body));
        if (!lock.Succeeded()) return 0;
        const Body& b = lock.GetBody();
        group = b.GetCollisionGroup();
        shape = b.GetShape();
        pose = b.GetCenterOfMassTransform();
        self = b.GetUserData();
    }
    CollideShapeSettings settings;
    AllHitCollisionCollector<CollideShapeCollector> collector;
    MaskFilter layers(filter->layer_mask);
    QueryBodies bodies(world->contacts, *filter);
    world->system.GetNarrowPhaseQuery().CollideShape(shape, Vec3::sOne(), pose, settings, RVec3::sZero(), collector, {}, layers, bodies);
    std::map<uint64_t, std::pair<uint32_t, uint32_t>> found;  // user -> lowest (other_part, part)
    for (const CollideShapeResult& hit : collector.mHits) {
        if (hit.mBodyID2 == BodyID(body)) continue;
        BodyLockRead lock(world->system.GetBodyLockInterface(), hit.mBodyID2);
        if (!lock.Succeeded() || lock.GetBody().GetUserData() == self) continue;
        if (!group.CanCollide(lock.GetBody().GetCollisionGroup())) continue;
        const uint64_t user = lock.GetBody().GetUserData();
        const std::pair<uint32_t, uint32_t> parts{
            shape_part(lock.GetBody().GetShape(), hit.mSubShapeID2), shape_part(shape.GetPtr(), hit.mSubShapeID1)};
        auto [at, fresh] = found.emplace(user, parts);
        if (!fresh && parts < at->second) at->second = parts;
    }
    if (out != nullptr) {
        size_t i = 0;
        for (const auto& [user, parts] : found) {
            if (i == cap) break;
            out[i++] = CjBodyOverlap{user, parts.second, parts.first};
        }
    }
    return found.size();
}

size_t cj_overlap_box(CjWorld* world, const float min[3], const float max[3], uint16_t layer_mask, uint64_t* out, size_t cap) {
    if (world == nullptr || min == nullptr || max == nullptr) return 0;
    for (int k = 0; k < 3; ++k) {
        if (!std::isfinite(min[k]) || !std::isfinite(max[k]) || min[k] > max[k]) return 0;
    }
    AllHitCollisionCollector<CollideShapeBodyCollector> hits;
    MaskFilter filter(layer_mask);
    world->system.GetBroadPhaseQuery().CollideAABox(AABox(vec3(min), vec3(max)), hits, {}, filter);
    NotInner bodies(world->contacts);
    size_t count = 0;
    for (const BodyID& id : hits.mHits) {
        if (!bodies.ShouldCollide(id)) continue;
        BodyLockRead lock(world->system.GetBodyLockInterface(), id);
        if (!lock.Succeeded() || !bodies.ShouldCollideLocked(lock.GetBody())) continue;
        if (out != nullptr && count < cap) out[count] = lock.GetBody().GetUserData();
        ++count;
    }
    return count;
}

size_t cj_world_save(CjWorld* world, uint8_t* out, size_t cap) {
    if (world == nullptr) return 0;
    StateRecorderImpl recorder;
    world->system.SaveState(recorder);
    return copy_out(recorder.GetData(), out, cap);
}

bool cj_world_restore(CjWorld* world, const uint8_t* data, size_t len) {
    if (world == nullptr || data == nullptr) return false;
    StateRecorderImpl recorder;
    recorder.WriteBytes(data, len);
    return world->system.RestoreState(recorder);
}

CjCharacter* cj_character_create(CjWorld* world, const CjCharacterDesc* d) {
    if (world == nullptr || d == nullptr || d->layer >= CJ_LAYERS || !positive(d->radius) ||
        !(d->height > 2.0f * d->radius) || !(d->max_slope_radians > 0.0f) || d->step_height < 0.0f)
        return nullptr;
    float half_cylinder = 0.5f * d->height - d->radius;
    RefConst<Shape> capsule = new CapsuleShape(half_cylinder, d->radius);
    Ref<CharacterVirtualSettings> settings = new CharacterVirtualSettings();
    settings->mShape = new RotatedTranslatedShape(Vec3(0, 0.5f * d->height, 0), Quat::sIdentity(), capsule);
    settings->mMaxSlopeAngle = d->max_slope_radians;
    settings->mSupportingVolume = Plane(Vec3::sAxisY(), -d->radius);
    settings->mInnerBodyShape = settings->mShape;
    settings->mInnerBodyLayer = object_layer(d->layer, true);
    auto* character = new CjCharacter();
    character->inner = new CharacterVirtual(settings, vec3(d->position), Quat::sIdentity(), d->user, &world->system);
    character->world = world;
    character->group = collision_group(*world, d->groups);
    {
        BodyLockWrite lock(world->system.GetBodyLockInterface(), character->inner->GetInnerBodyID());
        if (lock.Succeeded()) lock.GetBody().SetCollisionGroup(character->group);
    }
    world->contacts.AddInner(character->inner->GetInnerBodyID());
    character->layer = d->layer;
    character->step_height = d->step_height;
    character->cos_max_slope = std::cos(d->max_slope_radians);
    return character;
}

void cj_character_destroy(CjCharacter* character) {
    if (character == nullptr) return;
    character->world->contacts.RemoveInner(character->inner->GetInnerBodyID());
    delete character;
}

void cj_character_move(CjWorld* world, CjCharacter* c, const float velocity[3], float launch, float dt) {
    if (world == nullptr || c == nullptr || !(dt > 0.0f)) return;
    Vec3 gravity = world->system.GetGravity();
    Vec3 current = c->inner->GetLinearVelocity();
    bool launching = launch > 0.0f && std::isfinite(launch);
    if (launching) c->launched = true;
    else if (c->launched && current.GetY() <= 0.0f) c->launched = false;
    bool standing = c->told == CjCharacter::Ground::Found
                        ? c->inner->GetGroundState() == CharacterBase::EGroundState::OnGround
                        : c->told == CjCharacter::Ground::Yes;
    c->told = CjCharacter::Ground::Found;
    bool grounded = !c->launched && standing;
    float vertical = launching ? launch : grounded ? 0.0f : current.GetY() + gravity.GetY() * dt;
    c->inner->SetLinearVelocity(Vec3(velocity[0], vertical, velocity[2]));
    CharacterVirtual::ExtendedUpdateSettings settings;
    settings.mWalkStairsStepUp = Vec3(0, c->step_height, 0);
    if (c->launched) settings.mStickToFloorStepDown = Vec3::sZero();
    const CharacterFilters f(*world, *c);
    c->inner->ExtendedUpdate(dt, gravity, settings, f.broad, f.objects, f.bodies, {}, world->temp);
}

uint32_t cj_character_inner_body(const CjCharacter* c) {
    return c == nullptr ? CJ_NO_BODY : c->inner->GetInnerBodyID().GetIndexAndSequenceNumber();
}

void cj_character_position(const CjCharacter* c, float out[3]) {
    if (c == nullptr || out == nullptr) return;
    store(Vec3(c->inner->GetPosition()), out);
}

void cj_character_teleport(CjCharacter* c, const float position[3], bool reset_velocity) {
    if (c == nullptr || position == nullptr) return;
    for (int i = 0; i < 3; ++i)
        if (!std::isfinite(position[i])) return;
    c->inner->SetPosition(vec3(position));
    if (reset_velocity) {
        c->inner->SetLinearVelocity(Vec3::sZero());
        c->launched = false;
    }
}

bool cj_character_on_ground(const CjCharacter* c) {
    return c != nullptr && c->inner->GetGroundState() == CharacterBase::EGroundState::OnGround;
}

void cj_character_state(const CjCharacter* c, CjCharacterState* out) {
    if (c == nullptr || out == nullptr) return;
    *out = CjCharacterState{};
    const CharacterVirtual& inner = *c->inner;
    switch (inner.GetGroundState()) {
        case CharacterBase::EGroundState::OnGround: out->ground = CJ_GROUND_ON_GROUND; break;
        case CharacterBase::EGroundState::OnSteepGround: out->ground = CJ_GROUND_ON_STEEP; break;
        case CharacterBase::EGroundState::NotSupported: out->ground = CJ_GROUND_NOT_SUPPORTED; break;
        default: out->ground = CJ_GROUND_IN_AIR; break;
    }
    if (out->ground != CJ_GROUND_IN_AIR) {
        store(inner.GetGroundNormal(), out->ground_normal);
        out->ground_user = inner.GetGroundUserData();
    }
    store(inner.GetLinearVelocity(), out->velocity);
    for (const CharacterContact& contact : inner.GetActiveContacts()) {
        if (!contact.mHadCollision || contact.mWasDiscarded) continue;
        float up = contact.mSurfaceNormal.GetY();
        if (up <= -c->cos_max_slope) {
            out->on_ceiling = true;
        } else if (up < c->cos_max_slope && !out->on_wall) {
            out->on_wall = true;
            store(contact.mSurfaceNormal, out->wall_normal);
        }
    }
}

size_t cj_character_save(const CjCharacter* c, uint8_t* out, size_t cap) {
    return c == nullptr ? 0 : copy_out(character_bytes(*c), out, cap);
}

bool cj_character_restore(CjCharacter* c, const uint8_t* data, size_t len) {
    if (c == nullptr || data == nullptr) return false;
    const std::string bytes(reinterpret_cast<const char*>(data), len);
    if (!character_bytes_fit(*c, bytes)) return false;
    const std::string before = character_bytes(*c);
    read_character(*c, bytes);
    const bool valid = character_is_sound(*c->inner);
    if (!valid) read_character(*c, before);
    c->inner->SetPosition(c->inner->GetPosition());  // the inner body follows
    return valid;
}

bool cj_character_correct(CjWorld* world, CjCharacter* c, const float position[3], const float velocity[3],
                          bool on_ground) {
    if (world == nullptr || c == nullptr || position == nullptr || velocity == nullptr) return false;
    for (int i = 0; i < 3; ++i)
        if (!std::isfinite(position[i]) || !std::isfinite(velocity[i])) return false;
    c->inner->SetPosition(vec3(position));
    c->inner->SetLinearVelocity(vec3(velocity));
    c->launched = !on_ground && velocity[1] > 0.0f;  // only a launch makes a character rise
    c->told = on_ground ? CjCharacter::Ground::Yes : CjCharacter::Ground::No;
    const CharacterFilters f(*world, *c);
    c->inner->RefreshContacts(f.broad, f.objects, f.bodies, {}, world->temp);
    return true;
}

}  // extern "C"
