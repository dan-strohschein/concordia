//! Perf measurement (not a gate, M2 2.4b.2): a crowd of cheap unskinned meshes at 1,000 and
//! 100,000 entities, 1080p with a shadow-casting sun. Times each stage separately: full
//! extraction, the scene cache's update after every entity moved (a playing crowd), and the
//! render thread's applying it, interpolating (`RenderScene::world_at`) and drawing, frames
//! overlapping as a game's do. Run with `cargo bench -p concordia-render --bench crowd_100k`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use concordia_assets::{Builtin, MeshRenderer};
use concordia_core::id::DeterministicIdGen;
use concordia_core::math::{Quat, Vec3};
use concordia_render::shadow::CascadeSettings;
use concordia_render::{
    Camera, DirectionalLight, FrameCallbacks, MemoryAssets, Projection, RenderRequest, RenderScene,
    RenderWorld, Renderer, SceneCache, SceneDelta,
};
use concordia_scene::builtin::Transform;
use concordia_shaders::{SlangToolchain, SlangcCompiler};
use concordia_terra::World;

fn main() {
    let backend = concordia_rhi_select::choose_from_env(Default::default()).expect("a backend");
    let Ok(device) = concordia_rhi_select::new_headless(backend) else {
        eprintln!("crowd_100k: no GPU device; skipped");
        return;
    };
    let compiler = SlangcCompiler::new(SlangToolchain::locate().expect("run `just slang-fetch`"));
    let mut renderer = Renderer::new(Arc::from(device), Box::new(compiler)).expect("renderer");
    for n in [1_000u32, 100_000] {
        let (mut world, mut assets) = crowd(n);
        let extract = median(5, || {
            std::hint::black_box(RenderWorld::extract(&world));
        });
        let mut cache = SceneCache::default();
        let mut scene = RenderScene::default();
        scene.apply(cache.update(&world));
        let request = RenderRequest {
            camera: None,
            view: None,
            width: 1920,
            height: 1080,
            overlays: None,
            view_mode: Default::default(),
            debug: Vec::new(),
            rigs: Vec::new(),
            ui: Default::default(),
        };
        // As a game: one tick, then two frames between it and the last, overlapping on the GPU.
        let mut at: [Vec<Duration>; 4] = Default::default();
        let mut time = |stage: usize, f: &mut dyn FnMut()| {
            let start = Instant::now();
            f();
            at[stage].push(start.elapsed());
        };
        let mut waited = Vec::new();
        for _ in 0..TICKS {
            shift(&mut world);
            let mut delta = SceneDelta::none();
            time(0, &mut || delta = cache.update(&world));
            time(1, &mut || {
                scene.apply_tick(std::mem::replace(&mut delta, SceneDelta::none()))
            });
            for alpha in [0.25, 0.75] {
                time(2, &mut || {
                    std::hint::black_box(scene.world_at(alpha));
                });
                let world = scene.world_at(alpha);
                time(3, &mut || {
                    let none = FrameCallbacks::default();
                    let drew = renderer.render_offscreen(world, &mut assets, &request, none);
                    drew.expect("render");
                });
                waited.push(renderer.gpu_wait());
            }
        }
        for (frame, waited) in at[3].iter_mut().zip(&waited) {
            *frame -= *waited;
        }
        let [update, apply, blend, frame] = at.map(middle).map(ms);
        println!(
            "crowd_100k {n}: extract {:.1} ms; game thread: cache update {update:.1} ms; render thread: apply {apply:.1} ms, interpolate {blend:.1} ms, frame {frame:.1} ms (and {:.1} ms waiting for the GPU); {} draw calls, {} culled",
            ms(extract),
            ms(middle(waited)),
            renderer.stats().draw_calls,
            renderer.stats().culled,
        );
    }
}

/// Ticks measured.
const TICKS: usize = 20;

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn median(runs: usize, mut f: impl FnMut()) -> Duration {
    let time = |_| {
        let start = Instant::now();
        f();
        start.elapsed()
    };
    middle((0..runs).map(time).collect())
}

fn middle(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

/// Moves every entity a little, as a playing crowd would each tick.
fn shift(world: &mut World) {
    let mut query = world.query::<&mut Transform>().unwrap();
    query.for_each(world, |_, t| t.translation.x += 0.01);
}

/// `n` cubes on a 1 m grid under an orthographic camera that sees all of them, and a sun.
pub fn crowd(n: u32) -> (World, MemoryAssets) {
    let (mut world, mut ids, mut assets) = (
        World::new(),
        DeterministicIdGen::new(1),
        MemoryAssets::default(),
    );
    let mesh = assets.insert_mesh("cube", Builtin::mesh("cube").unwrap());
    let material = assets.insert_material(
        "paint",
        concordia_assets::Material::from_slab(concordia_assets::Slab::default()),
    );
    let side = (n as f32).sqrt().ceil() as u32;
    for i in 0..n {
        let e = world.spawn(&mut ids).unwrap();
        let at = Vec3::new(
            (i % side) as f32 - side as f32 / 2.0,
            0.0,
            (i / side) as f32 - side as f32 / 2.0,
        );
        let t = Transform {
            translation: at,
            scale: Vec3::splat(0.4),
            ..Transform::default()
        };
        world.insert(e, t).unwrap();
        let r = MeshRenderer {
            mesh: mesh.clone(),
            material: material.clone(),
            cast_shadows: true,
            ..Default::default()
        };
        world.insert(e, r).unwrap();
    }
    let iso = Quat::from_euler(
        concordia_core::math::EulerRot::YXZ,
        std::f32::consts::FRAC_PI_4,
        -35.264f32.to_radians(),
        0.0,
    );
    let camera = world.spawn(&mut ids).unwrap();
    let t = Transform {
        translation: iso * Vec3::new(0.0, 0.0, side as f32 * 2.0),
        rotation: iso,
        scale: Vec3::ONE,
    };
    world.insert(camera, t).unwrap();
    let c = Camera {
        projection: Projection::Orthographic {
            height: side as f32 * 1.1,
            near: 0.1,
            far: side as f32 * 4.0,
        },
        ..Camera::default()
    };
    world.insert(camera, c).unwrap();
    let sun = world.spawn(&mut ids).unwrap();
    let rotation = Quat::from_rotation_arc(Vec3::NEG_Z, Vec3::new(-0.4, -1.0, -0.6).normalize());
    world
        .insert(
            sun,
            Transform {
                rotation,
                ..Transform::default()
            },
        )
        .unwrap();
    let light = DirectionalLight {
        color: [1.0; 3],
        illuminance_lux: 20_000.0,
        shadows: Some(CascadeSettings::default()),
        ..Default::default()
    };
    world.insert(sun, light).unwrap();
    (world, assets)
}
