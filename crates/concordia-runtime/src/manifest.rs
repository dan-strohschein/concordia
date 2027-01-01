//! `concordia.toml`: every section is optional and unknown keys are errors.

use concordia_platform::WindowDesc;
use concordia_render_types::settings;
use serde::{Deserialize, Serialize};

/// `[net]`: the session role, addresses, player cap, budgets and checkpoints.
pub use concordia_net_engine::{NetRole, NetSection};

/// The whole manifest.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Manifest {
    /// `[project]`.
    pub project: ProjectSection,
    /// `[scene]`.
    pub scene: SceneSection,
    /// `[sim]`.
    pub sim: SimSection,
    /// `[journal]`.
    pub journal: JournalSection,
    /// `[window]` (used by `concordia run`).
    pub window: WindowDesc,
    /// `[input]`.
    pub input: InputSection,
    /// `[physics]`; the physics module runs only if this section exists.
    pub physics: Option<PhysicsSection>,
    /// `[assets]`; the asset database (image and glTF importers) runs only if this section exists.
    pub assets: Option<AssetsSection>,
    /// `[render]`; render components and `capture.screenshot` exist only if this section exists.
    pub render: Option<RenderSection>,
    /// `[studio]`; Agent Studio (`task.*`, `studio.*`) runs only if this section exists.
    pub studio: Option<StudioSection>,
    /// `[scripts]`; gameplay modules and `script.reload` run only if this section exists.
    pub scripts: Option<ScriptsSection>,
    /// `[replay]`; `replay.record` and `replay.run` exist only if this section exists.
    pub replay: Option<ReplaySection>,
    /// `[gen]`: generated content (`gen.list`, `gen.run`; M3 3.7).
    #[serde(rename = "gen")]
    pub generators: Option<concordia_gen_api::GenConfig>,
    /// `[anim]`; animation components and play processors exist only if this section exists (needs `[assets]`).
    pub anim: Option<AnimSection>,
    /// `[rig]`; `RigInstance`, the rig processors and the `.rig.ron` importer exist only if this
    /// section exists (needs `[assets]` and `[anim]`; M12).
    pub rig: Option<RigSection>,
    /// `[ai]`; brains (`ai.Brain`, behavior trees from `.bt.ron` files), `ai.*` and `ai.think`
    /// exist only if this section exists (M4 4.12).
    pub ai: Option<AiSection>,
    /// `[audio]`; audio components, `audio.*` and the mixer exist only if this section exists
    /// (cues load through `[assets]`).
    pub audio: Option<AudioSection>,
    /// `[nav]`; navigation components and `nav.*` exist only if this section exists (navmeshes are
    /// built from `[physics]` colliders).
    pub nav: Option<NavSection>,
    /// `[ui]`; UI components, `ui.inspect` and the UI pass exist only if this section exists
    /// (images, fonts and themes load through `[assets]`).
    pub ui: Option<UiSection>,
    /// `[fracture]`; `fracture.generate` and `fracture.inspect` exist only if this section exists
    /// (meshes load through `[assets]`; M8 8.1).
    pub fracture: Option<FractureSection>,
    /// `[destruction]`; breakables break in play only if this section exists (recipes load
    /// through `[fracture]`'s store and `[assets]`; bodies need `[physics]`; M8 8.3).
    pub destruction: Option<DestructionSection>,
    /// `[cloth]`; `cloth.*` and garments in play exist only if this section
    /// exists (meshes load through `[assets]`; M8 8.7).
    pub cloth: Option<ClothSection>,
    /// `[vfx]`; the `VfxEffect` component, `VfxBurst` and the effect importers exist only if this
    /// section exists (effects load through `[assets]`; M11 11.5).
    pub vfx: Option<concordia_sparx::engine::VfxSettings>,
    /// `[plugins]`: Evolve plugins by id, each from a path or a pinned git revision (M6 6.1;
    /// parsed only, nothing loads them yet). Absent, the manifest serialises as before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugins: Option<concordia_evolve::PluginsSection>,
    /// `[saves]` (M21 21.26): save games and user settings exist only if this section exists.
    /// Absent, the manifest serialises as before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saves: Option<SavesSection>,
    /// `[net]` (M22 22.2c): a server or client session; absent or `role = "standalone"`, the
    /// engine runs exactly as without networking. Absent, the manifest serialises as before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub net: Option<NetSection>,
    /// `[package]` (M19 19.9): what `concordia package` calls the game's build. Absent, the
    /// manifest serialises as before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package: Option<PackageSection>,
    /// `[import.<format>]` (M21 21.42): each import format's own settings (e.g.
    /// `[import.godot] always_import`), checked by that format when it reads. Absent, the
    /// manifest serialises as before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub import: Option<std::collections::BTreeMap<String, serde_json::Value>>,
}

/// `[saves]`: where the player's saves and settings live.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SavesSection {
    /// The per-user folder's name (default: the project name, which must then be a safe name).
    pub game_id: Option<String>,
    /// `project` (the default: `.concordia/user`, for development) or `user` (the platform's
    /// per-user folder, as a shipped game).
    pub location: SaveLocation,
}

/// Where `[saves]` keeps the player's data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SaveLocation {
    /// `<project>/.concordia/user`.
    #[default]
    Project,
    /// The platform's per-user folder for the game id.
    User,
}

/// `[cloth]` (M8 8.10a): where garments are solved in play, and whether they are at all.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClothSection {
    /// `auto` (the GPU when one builds, the default), `cpu` or `gpu`.
    pub backend: concordia_cloth::BackendChoice,
    /// Solve garments in play (default true; false draws them skinned, e.g. on a server).
    pub simulate: bool,
}

impl Default for ClothSection {
    fn default() -> Self {
        let settings = concordia_cloth::ClothSettings::default();
        Self {
            backend: settings.backend,
            simulate: settings.simulate,
        }
    }
}

/// `[destruction]` (ADR-0180).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DestructionSection {
    /// The most bonds that break in one tick (at least 1; default 64).
    pub breaks_per_tick: std::num::NonZeroU32,
    /// The most debris alive at once (default 512).
    pub max_debris: u32,
    /// Seconds debris lives (0, the default: for ever).
    pub debris_lifetime: f32,
    /// Debris smaller than this many m³ loses its collision (default 0), or becomes
    /// `debris_burst`.
    pub min_debris_volume: f32,
    /// Small debris as a Sparx particle burst (M11 11.8b; needs `[vfx]`).
    pub debris_burst: Option<DebrisBurstSection>,
    /// Chips at every break, on top of the pieces (M11 11.8b follow-up; needs `[vfx]`).
    pub break_burst: Option<BreakBurstSection>,
}

/// `[destruction.break_burst]`: every break plays this effect's burst at the broken bonds, on top
/// of the pieces (presentation only).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BreakBurstSection {
    /// The `.vfx.ron` effect (`asset:<id>`).
    pub effect: concordia_assets::AssetRef,
    /// The emitter the burst spawns from.
    pub emitter: String,
    /// Particles per m² of broken bond (default 100; at least one a break).
    #[serde(default = "hundred")]
    pub particles_per_square_metre: f32,
    /// The most particles in break bursts alive at once (default 4096).
    #[serde(default = "max_burst_particles")]
    pub max_particles: std::num::NonZeroU32,
    /// Seconds a burst's effect lives, at least its particles' longest life (default 2).
    #[serde(default = "two")]
    pub lifetime: f32,
    /// Pass the motion the burst inherits to the effect's `linear`, `angular` and `blow`
    /// parameters (default false; the effect must declare them).
    #[serde(default)]
    pub inherit_motion: bool,
}

fn hundred() -> f32 {
    100.0
}

/// `[destruction.debris_burst]`: unanchored debris below `min_debris_volume` plays this effect's
/// burst instead of staying a fragment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DebrisBurstSection {
    /// The `.vfx.ron` effect (`asset:<id>`).
    pub effect: concordia_assets::AssetRef,
    /// The emitter the burst spawns from.
    pub emitter: String,
    /// Particles per piece (default 4).
    #[serde(default = "four")]
    pub particles_per_piece: std::num::NonZeroU32,
    /// The most particles in bursts alive at once (default 4096).
    #[serde(default = "max_burst_particles")]
    pub max_particles: std::num::NonZeroU32,
    /// Seconds a burst's effect lives, at least its particles' longest life (default 2).
    #[serde(default = "two")]
    pub lifetime: f32,
    /// Pass the motion the burst inherits to the effect's `linear`, `angular` and `blow`
    /// parameters (default false; the effect must declare them).
    #[serde(default)]
    pub inherit_motion: bool,
}

fn four() -> std::num::NonZeroU32 {
    std::num::NonZeroU32::new(4).unwrap_or(std::num::NonZeroU32::MIN)
}

fn max_burst_particles() -> std::num::NonZeroU32 {
    std::num::NonZeroU32::new(4096).unwrap_or(std::num::NonZeroU32::MIN)
}

fn two() -> f32 {
    2.0
}

impl Default for DestructionSection {
    fn default() -> Self {
        Self {
            breaks_per_tick: std::num::NonZeroU32::new(64).unwrap_or(std::num::NonZeroU32::MIN),
            max_debris: 512,
            debris_lifetime: 0.0,
            min_debris_volume: 0.0,
            debris_burst: None,
            break_burst: None,
        }
    }
}

/// `[fracture]` (no settings yet; ADR-0180).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FractureSection {}

/// `[ui]` (no settings yet; ADR-0060).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiSection {}

/// `[nav]` (ADR-0077).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NavSection {
    /// Most agent path plans per tick (at least 1; default 32).
    pub plans_per_tick: std::num::NonZeroU32,
    /// Most navmesh tiles rebuilt per tick when navigation geometry changes in play (at least 1;
    /// default 4; M21 21.46).
    pub rebuild_tiles_per_tick: std::num::NonZeroU32,
}

impl Default for NavSection {
    fn default() -> Self {
        Self {
            plans_per_tick: concordia_nav::AgentConfig::default().plans_per_tick,
            rebuild_tiles_per_tick: concordia_nav::DEFAULT_REBUILD_TILES_PER_TICK,
        }
    }
}

/// `[audio]` (ADR-0066).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AudioSection {
    /// The voice pool (1–256; default 32).
    pub voices: u16,
    /// A project-relative `.buses.ron` layout (default: Master, SFX and Music).
    pub buses: Option<String>,
    /// Where the mix goes.
    pub backend: AudioBackendChoice,
}

impl Default for AudioSection {
    fn default() -> Self {
        Self {
            voices: 32,
            buses: None,
            backend: AudioBackendChoice::Auto,
        }
    }
}

/// `[audio] backend`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioBackendChoice {
    /// The default device in `concordia run`; offline everywhere else.
    #[default]
    Auto,
    /// Always offline (sample-exact, no device).
    Offline,
    /// No mixing.
    None,
}

/// `[anim]` (no settings yet; ADR-0074).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AnimSection {}

/// `[rig]` (no settings yet; M12, ADR-0262).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RigSection {}

/// `[ai]` (M4 4.12).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AiSection {
    /// Agents that re-think their tree a tick (the rest keep running their tasks).
    pub agents_per_tick: std::num::NonZeroU32,
    /// Perceivers that look a tick (all still hear and feel).
    pub sight_per_tick: std::num::NonZeroU32,
    /// Position-query points judged a tick (M23a).
    pub query_points_per_tick: std::num::NonZeroU32,
    /// Behavior trees (`.bt.ron` or `.graph.ron`) and behavior profiles (`.profile.ron`) that
    /// actors first use during play, loaded when play starts (M23a).
    pub preload: Vec<String>,
}

impl Default for AiSection {
    fn default() -> Self {
        Self {
            agents_per_tick: std::num::NonZeroU32::new(64).unwrap_or(std::num::NonZeroU32::MIN),
            sight_per_tick: std::num::NonZeroU32::new(64).unwrap_or(std::num::NonZeroU32::MIN),
            query_points_per_tick: std::num::NonZeroU32::new(256)
                .unwrap_or(std::num::NonZeroU32::MIN),
            preload: Vec::new(),
        }
    }
}

/// `[replay]` (no settings yet; ADR-0072).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReplaySection {}

/// `[scripts]`: the project's gameplay modules (ADR-0061, ADR-0062).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ScriptsSection {
    /// `[[scripts.module]]`, in load order.
    pub module: Vec<ScriptModuleSection>,
    /// Fuel (WebAssembly instructions, roughly) every WASM or graph run gets, at least 1
    /// (default 10,000,000; M21 21.35). Raise it for table-heavy runs that fault out of fuel.
    pub fuel_per_run: Option<u64>,
    /// Extra fuel per batch row and delivered signal, at least 1 (default 50,000).
    pub fuel_per_row: Option<u64>,
    /// Largest linear memory a WASM module may grow to, in MiB: 1..=4096 (default 64).
    pub memory_mib: Option<u32>,
}

impl ScriptsSection {
    /// The fuel budget: the defaults for what isn't set, checked.
    pub fn fuel(&self) -> Result<concordia_script_wasm::Fuel, String> {
        let default = concordia_script_wasm::Fuel::default();
        concordia_script_wasm::Fuel::new(
            self.fuel_per_run.unwrap_or(default.per_run),
            self.fuel_per_row.unwrap_or(default.per_row),
        )
        .map_err(|e| format!("[scripts] {e}"))
    }

    /// The WASM memory cap in bytes: `memory_mib`, checked, or the backend's default.
    pub fn memory_cap(&self) -> Result<usize, String> {
        match self.memory_mib {
            None => Ok(concordia_script_wasm::WasmConfig::default().memory_cap),
            Some(mib @ 1..=4096) => Ok(mib as usize * (1 << 20)),
            Some(mib) => Err(format!(
                "[scripts] memory_mib: {mib} is outside 1..=4096 (a WASM module addresses at most 4 GiB)"
            )),
        }
    }
}

/// How a gameplay module runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScriptModuleKind {
    /// A WebAssembly component (sandboxed).
    Wasm,
    /// A native module library (trusted, hot-reloadable).
    Native,
    /// A `.graph.ron` Event graph (compiled to WASM; M4 4.10b).
    Graph,
}

/// `[[scripts.module]]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptModuleSection {
    /// `wasm`, `native` or `graph`.
    pub kind: ScriptModuleKind,
    /// Project-relative module file (a native library may omit its extension).
    pub path: String,
    /// The module's source: its crate folder, or a folder inside it (a native module's `src/` is
    /// checked for hidden state before every load). Build & Reload builds the crate (ADR-0384).
    pub source: Option<String>,
}

/// `[studio]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StudioSection {
    /// The Studio folder (project-relative): team.toml, agents/, skills/, tasks/.
    pub dir: String,
}

impl Default for StudioSection {
    fn default() -> Self {
        Self {
            dir: "studio".into(),
        }
    }
}

/// `[render]` (the device is created on the first capture).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RenderSection {
    /// Closures a pixel may evaluate, 1..=8; only lowers the platform's budget (ADR-0068).
    pub closure_budget: Option<u8>,
    /// Time each pass of every frame (`render.stats` `passes`; `concordia perf run` sets it).
    pub perf_mode: bool,
    /// In perf mode, replay the particle draws in a timed pass of their own even where the device
    /// times them in place (M7 7.0b2; for checking the replay; Apple GPUs always replay).
    pub draw_replay: bool,
    /// GPU backend: `auto` (Metal on macOS, Vulkan elsewhere), `metal` or `vulkan`;
    /// `CONCORDIA_BACKEND` overrides it.
    pub backend: settings::BackendChoice,
    /// Draw static meshes with meshlets through the meshlet path (ADR-0100); on by default.
    pub meshlets: bool,
    /// Cull the meshlet path's instances and meshlets on the GPU (M4 4.4); on by default.
    pub culling: bool,
    /// Pixels of error a mesh's level of detail may show at bias 1 (M21 21.89; Godot's
    /// `threshold_pixels`): 1 by default, 0 draws every mesh in full.
    pub mesh_lod_threshold: f32,
    /// The fewest pixels across an object's bounds may cover and still be drawn (M7 7.0d): 0, the
    /// default, draws every size. Smaller ones still cast shadows and bounce light.
    pub min_object_pixels: f32,
    /// The temporal resolve: `own` (the default since M9 9.0b6), `off` or `metalfx` (M4 4.6).
    pub temporal: settings::TemporalBackend,
    /// Output over internal size while `temporal` is on: 1.0 (the default), 1.5 or 2.0.
    pub upscale: settings::Upscale,
    /// The sun's shadows: `vsm` (the default since M9 9.0b6; falls back to `csm` where the device
    /// can't run virtual shadow maps) or `csm`.
    pub shadows: settings::ShadowTechnique,
    /// `[render.vsm]`: the virtual shadow maps' pool, levels and biases.
    pub vsm: settings::VsmSettings,
    /// Diffuse GI: `photon` (the default since M9 9.10; probes where the device can't run Photon),
    /// `probes` (M4 4.8) or `off`.
    pub gi: settings::GiTechnique,
    /// `[render.probes]`: GI's probe volume (rays, probe counts, spacing, an optional fixed centre).
    pub probes: settings::GiSettings,
    /// Photon's tier: `low` (probes), `medium`, `high` or `epic` (M9 9.9b); unset, the device's
    /// default (`high` with hardware ray tracing, else `medium`).
    pub gi_tier: Option<settings::GiTier>,
    /// `[render.fog]`: how a scene's `Fog` is drawn (on; froxels across, down and deep; reach).
    pub fog: settings::FogSettings,
}

impl Default for RenderSection {
    fn default() -> Self {
        Self {
            closure_budget: None,
            perf_mode: false,
            draw_replay: false,
            backend: Default::default(),
            meshlets: true,
            culling: true,
            mesh_lod_threshold: concordia_render_types::DEFAULT_LOD_THRESHOLD,
            min_object_pixels: 0.0,
            temporal: settings::TemporalBackend::own,
            upscale: Default::default(),
            shadows: settings::ShadowTechnique::vsm,
            vsm: Default::default(),
            gi: settings::GiTechnique::photon,
            probes: Default::default(),
            gi_tier: None,
            fog: Default::default(),
        }
    }
}

/// `[assets]` (no settings yet).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AssetsSection {}

/// `[project]`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProjectSection {
    /// Project name.
    pub name: String,
}

/// `[package]`: a packaged game's version, icon and identity. Only the packager reads it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PackageSection {
    /// The game's version (default `0.1.0`).
    pub version: Option<String>,
    /// The game's icon: a project-relative square PNG of at least 256 pixels (default: the
    /// engine's).
    pub icon: Option<String>,
    /// The macOS bundle identifier (default `dev.concordia.<game>`).
    pub identifier: Option<String>,
}

/// `[scene]`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SceneSection {
    /// Scene opened by default (project-relative).
    pub main: Option<String>,
}

/// `[sim]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SimSection {
    /// Fixed tick rate.
    pub rate_hz: u32,
    /// Play-world RNG seed.
    pub seed: u64,
}

impl Default for SimSection {
    fn default() -> Self {
        Self {
            rate_hz: 60,
            seed: 0,
        }
    }
}

/// `[journal]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct JournalSection {
    /// fsync every journal write.
    pub sync: bool,
}

impl Default for JournalSection {
    fn default() -> Self {
        Self { sync: true }
    }
}

/// `[physics]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PhysicsSection {
    /// Gravity in m/s².
    pub gravity: [f32; 3],
    /// Most bodies per world (1..=65536).
    pub max_bodies: u32,
    /// Engine layer pairs that collide (0..16 each); none means every layer collides.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer_pairs: Option<Vec<[u8; 2]>>,
}

impl Default for PhysicsSection {
    fn default() -> Self {
        Self {
            gravity: [0.0, -9.81, 0.0],
            max_bodies: 16_384,
            layer_pairs: None,
        }
    }
}

impl PhysicsSection {
    /// The physics settings it describes (a pair naming a layer past 16 is skipped; `check`
    /// refuses it at load).
    pub fn settings(&self) -> concordia_physics::PhysicsSettings {
        use concordia_physics::PhysicsLayer;
        let mut settings = concordia_physics::PhysicsSettings::default();
        settings.gravity = concordia_core::math::Vec3::from_array(self.gravity);
        settings.max_bodies = self.max_bodies;
        if let Some(pairs) = &self.layer_pairs {
            let all: Vec<PhysicsLayer> = (0..PhysicsLayer::COUNT)
                .filter_map(PhysicsLayer::new)
                .collect();
            for &a in &all {
                for &b in &all {
                    settings.set_collides(a, b, false);
                }
            }
            for [a, b] in pairs {
                if let (Some(a), Some(b)) = (PhysicsLayer::new(*a), PhysicsLayer::new(*b)) {
                    settings.set_collides(a, b, true);
                }
            }
        }
        settings
    }

    /// Why the section is invalid, if it is.
    pub fn check(&self) -> Result<(), String> {
        let count = concordia_physics::PhysicsLayer::COUNT;
        if self.layer_pairs.as_ref().is_some_and(Vec::is_empty) {
            return Err(
                "[physics] layer_pairs is empty, so nothing would collide; list the pairs \
                        that collide, or leave it unset for every layer to collide"
                    .to_owned(),
            );
        }
        match self
            .layer_pairs
            .iter()
            .flatten()
            .find(|pair| pair.iter().any(|l| *l >= count))
        {
            Some(pair) => Err(format!(
                "[physics] layer_pairs: {pair:?} names a layer past the engine's {count} (0..{count})"
            )),
            None => Ok(()),
        }
    }
}

/// `[input]`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct InputSection {
    /// Input map (`.input.ron`, project-relative); none means no actions.
    pub map: Option<String>,
}
