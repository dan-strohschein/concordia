//! World↔screen projection for gameplay (M21 21.28): `ScreenView` projects through the active
//! camera's reverse-Z matrix. Projecting a point and deprojecting the pixel gives the ray from the
//! camera through the point; points behind the camera don't project; a resized viewport is seen
//! through a matrix of the new aspect, so the view's centre still looks down the camera's axis.

use std::num::NonZeroUsize;
use std::sync::Arc;

use concordia_api::{Engine, EngineConfig, WorldSel};
use concordia_core::math::camera::rh::{proj::directx, view::look_at_mat4};
use concordia_core::math::{Mat4, Vec2, Vec3};
use concordia_input::{InputMap, InputModule, ScreenView, ViewLens};
use serde_json::json;

const EYE: Vec3 = Vec3::new(0.0, 5.0, 10.0);

/// A perspective camera at `EYE` looking at the origin (reverse-Z: near at depth 1).
fn perspective(aspect: f32) -> Mat4 {
    directx::perspective(1.0, aspect, 200.0, 0.1) * look_at_mat4(EYE, Vec3::ZERO, Vec3::Y)
}

/// An orthographic camera at `EYE` looking at the origin, 10 m tall.
fn orthographic(aspect: f32) -> Mat4 {
    let (h, w) = (5.0, 5.0 * aspect);
    directx::orthographic(-w, w, -h, h, 200.0, 0.1) * look_at_mat4(EYE, Vec3::ZERO, Vec3::Y)
}

fn view(clip_from_world: Mat4, viewport: Vec2) -> ScreenView {
    ScreenView {
        viewport,
        pointer: Vec2::ZERO,
        clip_from_world: Some(clip_from_world),
    }
}

fn distance_to_ray(point: Vec3, origin: Vec3, dir: Vec3) -> f32 {
    let along = (point - origin).dot(dir);
    (origin + dir * along - point).length()
}

const POINTS: [Vec3; 5] = [
    Vec3::ZERO,
    Vec3::new(3.0, 0.0, -2.0),
    Vec3::new(-4.0, 1.5, 3.0),
    Vec3::new(0.5, -1.0, 6.0),
    Vec3::new(12.0, 0.0, -30.0),
];

#[test]
fn project_then_deproject_gives_the_ray_through_the_point() {
    let viewport = Vec2::new(1280.0, 720.0);
    let v = view(perspective(viewport.x / viewport.y), viewport);
    for p in POINTS {
        let screen = v.project(p).unwrap_or_else(|| panic!("{p} projects"));
        let ray = v.deproject(screen).unwrap();
        let expected = (p - EYE).normalize();
        assert!(
            ray.dir().abs_diff_eq(expected, 1e-4),
            "{p}: {} vs {expected}",
            ray.dir()
        );
        assert!(distance_to_ray(p, ray.origin(), ray.dir()) < 1e-3, "{p}");
        assert!(
            (ray.origin() - EYE).length() < 0.2,
            "starts on the near plane"
        );
    }
    let centre = v.project(Vec3::ZERO).unwrap();
    assert!(centre.abs_diff_eq(viewport / 2.0, 1e-2), "{centre}");
}

#[test]
fn orthographic_rays_are_parallel_and_pass_through_the_point() {
    let viewport = Vec2::new(800.0, 600.0);
    let v = view(orthographic(viewport.x / viewport.y), viewport);
    let forward = (Vec3::ZERO - EYE).normalize();
    for p in POINTS.iter().take(4) {
        let screen = v.project(*p).unwrap();
        let ray = v.deproject(screen).unwrap();
        assert!(ray.dir().abs_diff_eq(forward, 1e-4), "{}", ray.dir());
        assert!(distance_to_ray(*p, ray.origin(), ray.dir()) < 1e-3, "{p}");
    }
}

#[test]
fn points_behind_the_camera_do_not_project() {
    let viewport = Vec2::new(1280.0, 720.0);
    let v = view(perspective(16.0 / 9.0), viewport);
    let behind = EYE + (EYE - Vec3::ZERO).normalize() * 3.0;
    assert!(v.is_behind(behind));
    assert_eq!(v.project(behind), None);
    assert!(!v.is_behind(Vec3::ZERO));
    // Off screen but in front still projects (outside the viewport).
    let wide = v.project(Vec3::new(500.0, 0.0, 0.0)).unwrap();
    assert!(wide.x > viewport.x, "{wide}");
    let o = view(orthographic(16.0 / 9.0), viewport);
    assert!(o.is_behind(behind) && o.project(behind).is_none());
    let none = ScreenView::default();
    assert!(none.is_behind(Vec3::ZERO) && none.project(Vec3::ZERO).is_none());
    assert!(none.deproject(Vec2::ZERO).is_none());
}

#[test]
fn bad_inputs_are_refused_without_panicking() {
    let v = view(perspective(1.0), Vec2::new(100.0, 100.0));
    assert_eq!(v.project(Vec3::NAN), None);
    assert!(v.deproject(Vec2::new(f32::INFINITY, 0.0)).is_none());
    let flat = view(perspective(1.0), Vec2::ZERO);
    assert_eq!(flat.project(Vec3::ZERO), None);
    assert!(flat.deproject(Vec2::ZERO).is_none());
}

/// In play, `ScreenView` follows the viewport events and the lens: after a resize from 800×600
/// to 1600×900 the camera's target still projects to the centre, and the pointer's ray is the
/// one through the pixel under it.
#[test]
fn screen_view_follows_viewport_resizes_in_play() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = EngineConfig::new(dir.path());
    config.deterministic_ids = Some(7);
    config.threads = NonZeroUsize::MIN;
    config.journal.sync = false;
    let lens: ViewLens = Arc::new(|_, vp: [f32; 2]| Some(perspective(vp[0] / vp[1])));
    config.modules = vec![Arc::new(
        InputModule::new(InputMap::starter()).with_lens(lens),
    )];
    let mut engine = Engine::new(config).unwrap();
    let session = engine.open_session();
    let ok = |engine: &mut Engine, method: &str, params: serde_json::Value| {
        engine
            .call(session, method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    };
    ok(
        &mut engine,
        "session.open",
        json!({"client": "test", "actor": "agent:test"}),
    );
    ok(
        &mut engine,
        "scene.new",
        json!({"path": "scenes/t.scene.ron", "name": "T"}),
    );
    let id: concordia_core::id::EntityId = ok(
        &mut engine,
        "entity.spawn",
        json!({"components": {"ScreenView": {}}}),
    )["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let read = |engine: &Engine| {
        engine
            .world(WorldSel::play)
            .unwrap()
            .get::<ScreenView>(id)
            .cloned()
            .unwrap()
    };
    ok(&mut engine, "sim.step", json!({"ticks": 1}));
    assert_eq!(read(&engine).clip_from_world, None, "no viewport yet");
    for (tick, (w, h)) in [(1u64, (800.0f32, 600.0f32)), (2, (1600.0, 900.0))] {
        ok(
            &mut engine,
            "input.inject",
            json!({"events": [
                {"tick": tick, "event": {"Viewport": {"width": w, "height": h}}},
                {"tick": tick, "event": {"PointerMove": {"x": w / 4.0, "y": h / 3.0}}},
            ]}),
        );
        ok(&mut engine, "sim.step", json!({"ticks": 1}));
        let v = read(&engine);
        assert_eq!(v.viewport, Vec2::new(w, h));
        assert_eq!(v.pointer, Vec2::new(w / 4.0, h / 3.0));
        let centre = v.project(Vec3::ZERO).unwrap();
        assert!(centre.abs_diff_eq(Vec2::new(w, h) / 2.0, 1e-2), "{centre}");
        let ray = v.pointer_ray().unwrap();
        let expected =
            concordia_input::pointer_ray(v.pointer, v.viewport, perspective(w / h).inverse())
                .unwrap();
        assert!(ray.dir().abs_diff_eq(expected.dir(), 1e-5));
        let hit = ray.at(ray.intersect_plane(Vec3::ZERO, Vec3::Y).unwrap());
        let back = v.project(hit).unwrap();
        assert!(back.abs_diff_eq(v.pointer, 1e-2), "{back} vs {}", v.pointer);
    }
}
