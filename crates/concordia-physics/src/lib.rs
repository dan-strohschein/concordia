//! Physics for Concordia: Jolt-backed rigid bodies, colliders, characters and raycasts, synced with
//! Terra each fixed tick and deterministic across runs, thread counts and spawn order (ADR-0041).
//!
//! Authoring data (`RigidBody`, `Collider`, `CharacterController`) lives in the scene; the Jolt world
//! ([`PhysicsRuntime`]) lives beside the play world and is rebuilt for every play session (ADR-0032).

mod components;
mod cursor;
mod error;
mod events;
mod jolt;
mod layers;
mod module;
mod mover;
mod query;
mod runtime;
mod script;
mod settings;
mod soft;
mod solids;

pub use components::{
    AxisLocks, BodyKind, CharacterController, CharacterLaunch, CharacterMotion, CharacterMover,
    CharacterState, Collider, ColliderShape, ContactReports, GroundState, HEIGHT_FIELD_MAX,
    Impulse, PhysicsDisabled, RigidBody, Sleep, check_height_field, check_triangle_mesh,
    height_field_mesh,
};
pub use concordia_script_protocol::body::{
    BodyOp, BodyQueue, CollisionExceptions, MoveInput, SleepChanged, Teleport,
};
pub use concordia_script_protocol::cursor::{CursorOut, CursorOver, CursorOverEvents, NotPickable};
pub use concordia_script_protocol::overlap::{OverlapBegan, OverlapEnded, OverlapEvents};
pub use cursor::{CURSOR_OVER, cursor_over};
pub use error::{MeshError, PhysicsError};
pub use events::{ContactBegan, ContactEnded, ContactImpact};
pub use jolt::hull_triangles;
pub use layers::{CollisionGroups, LayerMask, PhysicsLayer};
pub use module::{
    PhysicsCharacters, PhysicsModule, PhysicsQueries, PhysicsRaycast, RaycastHit, RaycastParams,
    RaycastResult,
};
pub use mover::{INPUT_SECONDS, MOVER};
pub use query::{QueryFilter, QueryShape, Trace};
pub use runtime::{NearbyBody, PhysicsRuntime, RayHit, SavedCharacter, StateHash, TickReport};
pub use settings::PhysicsSettings;
pub use soft::{SoftReference, SoftSheet};
pub use solids::{StaticSolid, static_solids};
