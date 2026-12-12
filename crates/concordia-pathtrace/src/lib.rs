//! The reference path tracer (M4 4.1b, ADR-0101): a test oracle for the renderer, built so that
//! a GPU backend (4.1b3) and CPU-only rendering (M14) reuse its backend-neutral core. It never
//! depends on `concordia-render`.

mod backend;
pub mod cpu;
mod decal;
mod displace;
pub mod env;
mod error;
pub mod gpu;
pub mod module;
pub mod rng;
pub mod scene;
mod sky;
pub mod texture;
pub mod world;

pub use backend::{Backend, render};
pub use concordia_bvh::{
    Accel, Bvh, Hit, Instance, InstanceHit, Ray, Triangle, accel, bvh, geometry,
};
pub use cpu::{FireflyCap, HdrImage, LightPaths, Settings, render_cpu};
pub use decal::SceneDecal;
pub use env::EnvMap;
pub use error::PathTraceError;
pub use gpu::{GpuTracer, Traversal};
pub use module::{CaptureReference, PathTraceModule, Traced, trace};
pub use rng::SampleStream;
pub use scene::{Light, MaterialId, MeshId, Scene, SceneBuilder, ViewInputs};
pub use sky::{SKY_TABLE_SIZE, SceneSky};
pub use texture::SceneTexture;
pub use world::{
    AssetKind, LoadedAssets, View, asset_refs, scene_from_world, scene_from_world_at,
    scene_from_world_with,
};
