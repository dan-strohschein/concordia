/* Concordia's C API over Jolt Physics (crates/jolt-sys, ADR-0041). Positions are single precision. */
#ifndef CONCORDIA_JOLT_EXT_H
#define CONCORDIA_JOLT_EXT_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Jolt's version (from Jolt/Core/Core.h). */
void concordia_jolt_version(uint32_t* major, uint32_t* minor, uint32_t* patch);

/* Registers types and routes Jolt's allocations through counters. Idempotent and thread-safe. */
bool concordia_jolt_init(void);

/* Jolt heap blocks allocated and not yet freed since concordia_jolt_init. */
int64_t concordia_jolt_live_allocations(void);

/* Number of user collision layers; each body is on one. */
#define CJ_LAYERS 16

typedef struct CjWorld CjWorld;
typedef struct CjCharacter CjCharacter;

typedef struct CjWorldDesc {
    uint32_t max_bodies;
    /* Total threads used by a step, including the caller (1 = no workers). */
    uint32_t threads;
    float gravity[3];
    /* collide[i] has bit j set if layer i collides with layer j (kept symmetric by the caller). */
    uint16_t collide[CJ_LAYERS];
} CjWorldDesc;

typedef enum CjShapeKind {
    CJ_SHAPE_BOX = 0,      /* dims = half extents */
    CJ_SHAPE_SPHERE = 1,   /* dims[0] = radius */
    CJ_SHAPE_CAPSULE = 2,  /* dims[0] = half height of the cylinder part, dims[1] = radius */
    CJ_SHAPE_CYLINDER = 3, /* dims[0] = half height, dims[1] = radius */
    CJ_SHAPE_CONVEX_HULL = 4, /* points (x, y, z) in body space, point_count of them */
    CJ_SHAPE_COMPOUND = 5,    /* convex hulls: part i is points [part_ends[i-1], part_ends[i]) */
    CJ_SHAPE_MESH = 6,        /* triangles: points are vertices, part_ends 3 vertex indices each */
} CjShapeKind;

typedef enum CjMotion {
    CJ_MOTION_STATIC = 0,
    CJ_MOTION_KINEMATIC = 1,
    CJ_MOTION_DYNAMIC = 2,
} CjMotion;

/* Per-object collision groups (M21 21.95): two grouped objects interact when either's mask has a
   bit of the other's member; an ungrouped object interacts with every group. */
typedef struct CjGroups {
    bool grouped;
    uint32_t member;
    uint32_t mask;
} CjGroups;

typedef struct CjBodyDesc {
    uint64_t user;
    CjShapeKind shape;
    float dims[3];
    float offset[3];
    float position[3];
    float rotation[4]; /* x, y, z, w */
    float linear_velocity[3];
    float angular_velocity[3];
    CjMotion motion;
    uint8_t layer;
    bool sensor;
    bool ccd;
    float mass; /* <= 0: from shape density */
    float friction;
    float restitution;
    float linear_damping;
    float angular_damping;
    float gravity_scale;
    const float* points;       /* CONVEX_HULL, COMPOUND and MESH: 3 floats per point (else null) */
    uint32_t point_count;
    const uint32_t* part_ends; /* COMPOUND: increasing end indices into points; MESH: triangle
                                  vertex indices (else null) */
    uint32_t part_count;
    float offset_rotation[4]; /* the shape's rotation in body space, x, y, z, w (all 0: none) */
    float inertia[3];         /* principal moments of inertia (kg m²); <= 0 on an axis: from the
                                 shape */
    uint8_t locked_dofs;      /* bits 0-2: translation x, y, z; bits 3-5: rotation x, y, z
                                 (0: every axis free) */
    CjGroups groups;          /* per-object collision groups (M21 21.95) */
} CjBodyDesc;

typedef struct CjBodyState {
    float position[3];
    float rotation[4];
    float linear_velocity[3];
    float angular_velocity[3];
    bool active; /* awake: Jolt's IsActive (M21 21.91) */
} CjBodyState;

typedef struct CjContactEvent {
    uint64_t a; /* user value of the body with the lower Jolt id */
    uint64_t b;
    bool started; /* false: ended */
    bool sensor;
    /* Started only: closing speed along the normal times the pair's reduced mass (N s), the
     * first contact point (world space) and the unit contact normal from a towards b (the way
     * the contact pushes b). */
    float strength;
    float point[3];
    float normal[3];
} CjContactEvent;

typedef struct CjRayHit {
    uint64_t user;
    float fraction;
    float point[3];
    float normal[3];
} CjRayHit;

/* What a scene query sees (M21 21.27): bodies on `layer_mask`, of the kinds enabled, except the
 * user ids in `ignore` (sorted ascending, `ignore_count` of them). A grouped body is seen only when
 * one of its member groups is in `groups` (M21 21.97; an ungrouped body is in every group). */
typedef struct CjQueryFilter {
    uint16_t layer_mask;
    uint32_t groups; /* the groups seen, bit n for group n (Godot's query collision_mask) */
    bool solids;     /* bodies that aren't sensors */
    bool sensors;    /* sensor bodies (trigger volumes) */
    bool characters; /* characters' inner bodies */
    const uint64_t* ignore;
    uint32_t ignore_count;
} CjQueryFilter;

/* A query shape: CJ_SHAPE_BOX, _SPHERE, _CAPSULE or _CYLINDER (dims as in CjBodyDesc), posed. */
typedef struct CjQueryShape {
    CjShapeKind kind;
    float dims[3];
    float position[3];
    float rotation[4];
} CjQueryShape;

/* The ground state of a character after its last move (M21 21.27; Jolt's EGroundState). */
typedef enum CjGround {
    CJ_GROUND_ON_GROUND = 0,    /* standing on walkable ground */
    CJ_GROUND_ON_STEEP = 1,     /* touching ground too steep to walk */
    CJ_GROUND_NOT_SUPPORTED = 2, /* touching something that can't hold it */
    CJ_GROUND_IN_AIR = 3,       /* touching nothing below */
} CjGround;

/* A character's contact state after its last move. */
typedef struct CjCharacterState {
    CjGround ground;
    float ground_normal[3]; /* zero in the air */
    uint64_t ground_user;   /* user id of the body stood on; meaningful unless in the air */
    float velocity[3];      /* the velocity it moved with, after sliding */
    bool on_wall;           /* a contact too steep to stand on and not overhead */
    float wall_normal[3];   /* the first such contact's normal, zero without one */
    bool on_ceiling;        /* a contact overhead */
} CjCharacterState;

typedef struct CjCharacterDesc {
    float height; /* total capsule height */
    float radius;
    float max_slope_radians;
    float step_height;
    float position[3]; /* feet */
    uint8_t layer;
    uint64_t user; /* user data of its inner body, which only sensors see */
    CjGroups groups; /* its moves' and inner body's collision groups (M21 21.95) */
} CjCharacterDesc;

#define CJ_NO_BODY 0xffffffffu

CjWorld* cj_world_create(const CjWorldDesc* desc);
void cj_world_destroy(CjWorld* world);
/* Returns a body id, or CJ_NO_BODY if the desc is invalid or the world is full. */
uint32_t cj_body_add(CjWorld* world, const CjBodyDesc* desc);
void cj_body_remove(CjWorld* world, uint32_t body);
bool cj_body_state(CjWorld* world, uint32_t body, CjBodyState* out);
void cj_body_move_kinematic(CjWorld* world, uint32_t body, const float position[3], const float rotation[4], float dt);
/// Adds a linear impulse at the body's centre of mass and an angular impulse, and wakes it (M8 8.4b; dynamic bodies only; non-finite input is ignored).
void cj_body_add_impulse(CjWorld* world, uint32_t body, const float linear[3], const float angular[3]);
/// Wakes (true) or puts to sleep (false) a body (M8 8.4b).
void cj_body_set_active(CjWorld* world, uint32_t body, bool active);
/// Teleports a body to a pose and wakes it, keeping its velocity unless `reset_velocity`
/// (M21 21.43; Unreal's TeleportPhysics / ResetPhysics; non-finite input is ignored).
void cj_body_teleport(CjWorld* world, uint32_t body, const float position[3], const float rotation[4], bool reset_velocity);
/* Sets a moving body's velocities (M22 22.3-pre-b; non-finite input is ignored). */
void cj_body_set_velocity(CjWorld* world, uint32_t body, const float linear[3], const float angular[3]);
/* Rebuilds the broad phase, as a step would (M22 22.3-pre-b: for a world that never steps). */
void cj_world_optimize(CjWorld* world);
/* Replaces the pairs of bodies that never touch (`count` pairs, two body ids each; a
 * character's inner body id makes the character ignore the other body). Call between steps. */
void cj_world_set_ignored(CjWorld* world, const uint32_t* pairs, size_t count);
/* Returns Jolt's EPhysicsUpdateError bits (0 = ok). */
uint32_t cj_world_step(CjWorld* world, float dt, int32_t collision_steps);
/* Copies up to cap pending begin/end events into out (unordered), removes them, and returns how many were copied. */
size_t cj_world_drain_events(CjWorld* world, CjContactEvent* out, size_t cap);
size_t cj_world_pending_events(CjWorld* world);
/* Nearest hit along origin + t * dir_len for t in [0, 1] on layers in layer_mask. */
/* The triangles of the convex hull of `count` points (3 floats each), 9 floats per triangle into
 * `out` (room for `cap` triangles). Returns the hull's triangle count (only the first `cap` are
 * written), or 0 if the points have no hull (fewer than 4, all in a plane, not finite). */
size_t cj_convex_hull_triangles(const float* points, uint32_t count, float* out, size_t cap);

/* A soft body (M8 8.0d; the cloth solver's test reference): vertices at rest in world space,
 * per-vertex inverse masses (0 pins a vertex), triangles (3 indices each). Stretch, shear and bend
 * constraints come from the faces with these compliances (bend < 0: none). */
typedef struct CjSoftBodyDesc {
    const float* positions;
    const float* inv_masses;
    uint32_t vertex_count;
    const uint32_t* faces;
    uint32_t face_count;
    float compliance;
    float shear_compliance;
    float bend_compliance;
    uint32_t iterations;
    float gravity_factor;
} CjSoftBodyDesc;

/* Adds a soft body; CJ_NO_BODY if the desc is invalid (no vertices, an index out of range,
 * non-finite values). */
uint32_t cj_soft_body_add(CjWorld* world, const CjSoftBodyDesc* desc);

/* The soft body's vertex positions in world space into `out` (3 floats each, room for `cap`);
 * returns its vertex count, or 0 if `body` isn't a soft body. */
size_t cj_soft_body_positions(CjWorld* world, uint32_t body, float* out, size_t cap);

/* Hits along origin + t * dir_len for t in [0, 1] (M21 21.27): the nearest (all = false) or the
 * nearest on every body (all = true), sorted by fraction then user id. Writes up to `cap` into
 * `out` and returns how many there are. */
size_t cj_cast_ray(CjWorld* world, const float origin[3], const float dir_len[3], const CjQueryFilter* filter, bool all, CjRayHit* out, size_t cap);
/* As cj_cast_ray for `shape` swept by `dir_len` (fraction 0: overlapping at the start). */
size_t cj_cast_shape(CjWorld* world, const CjQueryShape* shape, const float dir_len[3], const CjQueryFilter* filter, bool all, CjRayHit* out, size_t cap);
/* The user ids of the bodies `shape` overlaps, ascending, up to `cap` into `out`; returns how many
 * there are (0 for an invalid shape). */
size_t cj_collide_shape(CjWorld* world, const CjQueryShape* shape, const CjQueryFilter* filter, uint64_t* out, size_t cap);
/* One body that another body's shape overlaps (M21 21.92): its user id, and the lowest
 * (other_part, part) pair of top-level shape parts that touch (a compound's child index, else 0). */
typedef struct CjBodyOverlap {
    uint64_t user;
    uint32_t part;
    uint32_t other_part;
} CjBodyOverlap;

/* The bodies `body`'s own shape overlaps where it is now (M21 21.38: overlap events), itself left
 * out, by ascending user id, up to `cap` into `out`; returns how many there are (0 for a missing
 * body). */
size_t cj_collide_body(CjWorld* world, uint32_t body, const CjQueryFilter* filter, CjBodyOverlap* out, size_t cap);
/* The user ids of the solid bodies on `layer_mask` whose bounds overlap the box from `min` to `max`
 * (no sensors, no characters' inner bodies) into `out` (room for `cap`, in no set order); returns
 * how many there are, or 0 for a null world or an empty or non-finite box. */
size_t cj_overlap_box(CjWorld* world, const float min[3], const float max[3], uint16_t layer_mask, uint64_t* out, size_t cap);
/* Serializes body state; returns the size needed (copies only if cap is large enough). */
size_t cj_world_save(CjWorld* world, uint8_t* out, size_t cap);
bool cj_world_restore(CjWorld* world, const uint8_t* data, size_t len);

CjCharacter* cj_character_create(CjWorld* world, const CjCharacterDesc* desc);
void cj_character_destroy(CjCharacter* character);
/* Moves with the given horizontal velocity, walking stairs up to step_height; applies gravity while airborne. */
/* A launch > 0 sets the vertical speed to it (a jump, Unreal's LaunchCharacter on Z) and keeps the
 * character airborne until it falls again. */
void cj_character_move(CjWorld* world, CjCharacter* character, const float velocity[3], float launch, float dt);
/* The character's inner body id (CJ_NO_BODY for null), for cj_world_set_ignored. */
uint32_t cj_character_inner_body(const CjCharacter* character);
void cj_character_position(const CjCharacter* character, float out[3]);
/* Teleports the character (and its inner body), keeping its velocity unless `reset_velocity`
 * (M21 21.43; non-finite input is ignored). */
void cj_character_teleport(CjCharacter* character, const float position[3], bool reset_velocity);
bool cj_character_on_ground(const CjCharacter* character);
/* The character's contact state after its last move (M21 21.27). */
void cj_character_state(const CjCharacter* character, CjCharacterState* out);
/* Serializes what a character's next move depends on: Jolt's own character state and the launch
 * flag (M22 22.3-pre-b); returns the size needed (copies only if cap is large enough). */
size_t cj_character_save(const CjCharacter* character, uint8_t* out, size_t cap);
/* Restores cj_character_save's bytes; false, with the character unchanged, if they are malformed. */
bool cj_character_restore(CjCharacter* character, const uint8_t* data, size_t len);
/* Puts the character where another simulation of it is (M22 22.3a): position, velocity and whether
 * it stands on walkable ground, which its next move goes by; contacts are found again there. False,
 * with the character unchanged, on non-finite input. */
bool cj_character_correct(CjWorld* world, CjCharacter* character, const float position[3], const float velocity[3],
                          bool on_ground);

#ifdef __cplusplus
}
#endif

#endif
