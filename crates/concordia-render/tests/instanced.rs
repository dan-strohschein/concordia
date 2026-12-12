//! Instanced meshes (M21 21.11; Unreal's Instanced and Hierarchical Instanced Static Mesh,
//! Godot's MultiMesh): one `InstancedMesh` draws every instance in one instanced draw, each
//! with its colour (times the vertex colour) and its custom data (`input.instance_custom`), as
//! the CPU oracle shades them and as the same instances drawn as separate entities; instances
//! outside the view are culled one by one and whole clusters at once; the meshlet paths draw
//! the same picture; an edit reaches the render side as only its range; and 100k instances,
//! mostly culled, stay within a frame bound (release).

mod common;

use std::time::Instant;

use common::{Scene, grid, meshlet_renderers, pixel, renderer, with_meshlets};
use concordia_assets::{
    AssetRef, InstancedMesh, Material, MaterialParams, MeshInstance, MeshRenderer, instance_block,
    instance_trs, read_material,
};
use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_material::MaterialProgram;
use concordia_material_graph::{ShaderIn, instance_rows_of};
use concordia_render::{
    CLUSTER_SIZE, Camera, Image, InstanceRows, Msaa, Projection, RenderScene, RenderWorld,
    SceneCache, SceneDelta, Tonemap,
};

const W: u32 = 240;
const H: u32 = 120;
/// World units across the image's height (the image is 6 × 3).
const ORTHO_H: f32 = 3.0;

/// An unlit white slab whose colour is the vertex colour (the instance's, on a mesh without
/// one) plus the instance's custom data.
const TINTED: &str = r#"(
    nodes: { "surface": Slab((base_color: (1.0, 1.0, 1.0, 1.0))) },
    root: "surface",
    unlit: true,
    shader: (
        nodes: {
            "c": (op: "input.vertex_color"),
            "k": (op: "input.instance_custom"),
            "sum": (op: "math.add", inputs: {"a": Link("c", "out"), "b": Link("k", "out")}),
        },
        drives: { "surface.base_color": Link("sum", "out") },
    ),
)"#;

fn camera() -> Camera {
    Camera {
        projection: Projection::Orthographic {
            height: ORTHO_H,
            near: 0.1,
            far: 100.0,
        },
        msaa: Msaa::Off,
        tonemap: Tonemap::Linear,
        exposure_ev100: 0.0,
        ..Camera::reference()
    }
}

/// The instances of the coloured field: 4 × 2 tiles, each its own colour and custom data.
fn coloured_field() -> Vec<MeshInstance> {
    let mut out = Vec::new();
    for row in 0..2 {
        for col in 0..4 {
            let k = (row * 4 + col) as f32;
            let x = -2.25 + 1.5 * col as f32;
            let y = 0.75 - 1.5 * row as f32;
            let mut i = instance_trs(Vec3::new(x, y, 0.0), Quat::IDENTITY, Vec3::splat(1.2));
            i.color = [0.1 + 0.1 * k, 0.8 - 0.1 * k, 0.3, 1.0];
            i.custom = [0.0, 0.0, 0.05 * k, 0.0];
            out.push(i);
        }
    }
    out
}

/// A scene drawing `instances` of the grid tile with `material`, as one `InstancedMesh` (or, with
/// `separate`, one entity each); the entity is returned.
fn field(
    material: Material,
    mesh: concordia_assets::MeshData,
    instances: &[MeshInstance],
    separate: bool,
) -> (Scene, EntityId) {
    let mut s = Scene::new();
    let m = s.material("m", material);
    let tile = s.assets.insert_mesh("tile", mesh);
    let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    match separate {
        false => {
            let mut c = InstancedMesh::new(tile, m, instances.to_vec());
            c.cast_shadows = false;
            s.world.insert(id, c).unwrap();
        }
        true => instances.iter().for_each(|i| {
            separate_entity(&mut s, &tile, &m, i);
        }),
    }
    s.camera(Vec3::new(0.0, 0.0, 20.0), Vec3::ZERO, camera());
    (s, id)
}

/// `i` as an entity of its own with a mesh renderer and its custom data.
fn separate_entity(s: &mut Scene, mesh: &AssetRef, material: &AssetRef, i: &MeshInstance) {
    let t = i.transform;
    let e = s.entity(t.translation, t.rotation, t.scale);
    let r = MeshRenderer {
        mesh: mesh.clone(),
        material: material.clone(),
        cast_shadows: false,
        ..Default::default()
    };
    s.world.insert(e, r).unwrap();
    let params = MaterialParams {
        custom: i.custom,
        ..MaterialParams::default()
    };
    s.world.insert(e, params).unwrap();
}

/// The image pixel at world point (x, y) on the z = 0 plane.
fn px(x: f32, y: f32) -> (u32, u32) {
    let world_w = ORTHO_H * W as f32 / H as f32;
    let u = ((x / world_w + 0.5) * W as f32) as u32;
    let v = ((0.5 - y / ORTHO_H) * H as f32) as u32;
    (u, v)
}

/// Linear to 8-bit sRGB.
fn srgb(linear: f32) -> f32 {
    let c = linear.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    s * 255.0
}

/// What the CPU oracle shades instance `i` of `material` with (unlit, head-on).
fn oracle(material: &Material, i: &MeshInstance) -> Vec3 {
    let program = MaterialProgram::compile(material).unwrap();
    let params = MaterialParams {
        custom: i.custom,
        ..MaterialParams::default()
    };
    let block = program
        .shader()
        .map(|s| instance_block(Some(&params), s))
        .unwrap_or_default();
    let point = ShaderIn {
        normal: [0.0, 0.0, 1.0],
        view: [0.0, 0.0, 1.0],
        camera: [0.0, 0.0, 20.0],
        instance: instance_rows_of(&block),
        color: i.color,
        ..Default::default()
    };
    let shaded = program.driven(&point, &|_, _| [1.0; 4]).program.unlit();
    shaded.color + shaded.emissive
}

/// Every instance's centre matches the oracle within 1.2 8-bit steps.
fn assert_matches_oracle(name: &str, image: &Image, material: &Material, field: &[MeshInstance]) {
    for (k, i) in field.iter().enumerate() {
        let want = oracle(material, i);
        let (x, y) = px(i.transform.translation.x, i.transform.translation.y);
        let got = pixel(image, x, y);
        for c in 0..3 {
            let err = (f32::from(got[c]) - srgb(want[c])).abs();
            assert!(
                err <= 1.2,
                "{name}: instance {k} channel {c}: got {got:?}, the oracle {want:?}"
            );
        }
    }
}

#[test]
fn an_instanced_field_matches_the_oracle_in_one_draw() {
    let Some(mut r) = renderer() else { return };
    let material = read_material(TINTED).unwrap();
    let instances = coloured_field();
    let (mut s, _) = field(material.clone(), grid(2), &instances, false);
    let image = s.render(&mut r, W, H);
    common::screenshot("21.11", "instanced_field", &image);
    assert_matches_oracle("instanced", &image, &material, &instances);
    let stats = r.stats();
    assert_eq!(stats.draws, 8, "{stats:?}");
    assert_eq!(stats.draw_calls, 1, "one instanced draw: {stats:?}");
    assert_eq!(stats.instances.instances, 8);
    assert_eq!(stats.instances.clusters, 1);
    assert_eq!(stats.instances.clusters_culled, 0);
    // Separate entities have no instance colour: compare with white instances.
    let white: Vec<MeshInstance> = instances
        .iter()
        .map(|i| MeshInstance {
            color: [1.0; 4],
            ..*i
        })
        .collect();
    let (mut one, _) = field(material.clone(), grid(2), &white, false);
    let instanced = one.render(&mut r, W, H);
    let (mut apart, _) = field(material, grid(2), &white, true);
    let separate = apart.render(&mut r, W, H);
    assert_eq!(
        common::differing(&instanced, &separate, 0),
        0,
        "the same picture as separate entities"
    );
}

#[test]
fn the_meshlet_paths_draw_instances_as_m1_does() {
    let Some(mut m1) = renderer() else { return };
    let material = read_material(TINTED).unwrap();
    let instances = coloured_field();
    let (mut want_scene, _) = field(material.clone(), grid(2), &instances, false);
    let want = want_scene.render(&mut m1, W, H);
    for mut r in meshlet_renderers() {
        let path = common::meshlet_path(&r);
        let (mut s, _) = field(material.clone(), with_meshlets(grid(2)), &instances, false);
        let got = s.render(&mut r, W, H);
        common::screenshot("21.11", &format!("instanced_{path:?}"), &got);
        assert_matches_oracle(&format!("{path:?}"), &got, &material, &instances);
        let off = common::differing(&want, &got, 2);
        assert!(off < 40, "{path:?}: {off} px differ from M1");
        assert_eq!(r.stats().meshlets.instances, 8, "{path:?}");
    }
}

/// A row of `n` small tiles along +X from x = -2, one unit apart.
fn row(n: usize) -> Vec<MeshInstance> {
    (0..n)
        .map(|k| {
            instance_trs(
                Vec3::new(-2.0 + k as f32, 0.0, 0.0),
                Quat::IDENTITY,
                Vec3::splat(0.5),
            )
        })
        .collect()
}

#[test]
fn instances_outside_the_view_are_culled_one_by_one_and_by_cluster() {
    let Some(mut r) = renderer() else { return };
    let material = read_material(TINTED).unwrap();
    let (mut s, id) = field(material, grid(1), &row(1000), false);
    let image = s.render(&mut r, W, H);
    common::screenshot("21.11", "instanced_row", &image);
    // The view spans x in [-3, 3]: tiles at -2 … 3 (half 0.25 wide) are in it.
    let stats = r.stats();
    assert_eq!(stats.draws, 6, "{stats:?}");
    assert_eq!(stats.culled, 994, "{stats:?}");
    assert_eq!(
        stats.instances.expanded, 64,
        "only the first cluster: {stats:?}"
    );
    assert_eq!(stats.draw_calls, 1);
    assert_eq!(stats.instances.instances, 1000);
    assert_eq!(stats.instances.clusters, 1000_u64.div_ceil(64));
    assert_eq!(
        stats.instances.clusters_culled, 15,
        "every cluster past the first is wholly outside: {stats:?}"
    );
    let lit = pixel(&image, px(3.0, 0.0).0 - 2, H / 2);
    assert!(lit[0] > 200, "the last tile in view is drawn: {lit:?}");
    // Moving the field so a cluster boundary (63 | 64) sits in view: tiles 61 … 67 are drawn and
    // both neighbouring clusters are tested one by one.
    s.world
        .get_mut::<concordia_scene::builtin::Transform>(id)
        .unwrap()
        .translation
        .x = -62.0;
    s.render(&mut r, W, H);
    let stats = r.stats();
    assert_eq!((stats.draws, stats.culled), (7, 993), "{stats:?}");
    assert_eq!(stats.instances.clusters_culled, 14, "{stats:?}");
}

#[test]
fn visible_count_draws_only_the_first_instances() {
    let Some(mut r) = renderer() else { return };
    let material = read_material(TINTED).unwrap();
    let (mut s, id) = field(material, grid(1), &row(6), false);
    s.world.get_mut::<InstancedMesh>(id).unwrap().visible = Some(2);
    let image = s.render(&mut r, W, H);
    assert_eq!(r.stats().draws, 2);
    let (bx, by) = px(1.0, 1.2);
    let background = pixel(&image, bx, by);
    let gone = pixel(&image, px(1.0, 0.0).0, H / 2);
    assert_eq!(gone, background, "instance 3 is not drawn");
    let drawn = pixel(&image, px(-1.0, 0.0).0, H / 2);
    assert_ne!(drawn, background, "instance 1 is drawn");
}

#[test]
fn an_edit_reaches_the_render_side_as_only_its_range() {
    let mut s = Scene::new();
    let tile = s.assets.insert_mesh("tile", grid(1));
    let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    let m = MeshRenderer::default().material;
    s.world
        .insert(id, InstancedMesh::new(tile, m, row(1000)))
        .unwrap();
    let mut cache = SceneCache::default();
    let mut scene = RenderScene::default();
    scene.apply(cache.update(&s.world));
    let moved: Vec<MeshInstance> = row(10)
        .into_iter()
        .map(|mut i| {
            i.transform.translation.y = 5.0;
            i
        })
        .collect();
    s.world
        .get_mut::<InstancedMesh>(id)
        .unwrap()
        .set(500, &moved)
        .unwrap();
    let delta = cache.update(&s.world);
    let SceneDelta::Changes { upserts, .. } = &delta else {
        panic!("a change, not a rebuild: {delta:?}");
    };
    let rows = &upserts[0].1.instanced.as_ref().unwrap().rows;
    match rows {
        InstanceRows::Patch { first, rows, len } => {
            assert_eq!((*first, rows.len(), *len), (500, 10, 1000));
        }
        InstanceRows::Whole(_) => panic!("the whole buffer was sent"),
    }
    scene.apply(delta);
    assert_same_instances(&mut scene, &s);
    // A new value (not an edit) is sent whole.
    let replaced = InstancedMesh::new(
        s.assets.insert_mesh("tile", grid(1)),
        MeshRenderer::default().material,
        row(3),
    );
    s.world.insert(id, replaced).unwrap();
    let delta = cache.update(&s.world);
    let SceneDelta::Changes { upserts, .. } = &delta else {
        panic!("{delta:?}");
    };
    let rows = &upserts[0].1.instanced.as_ref().unwrap().rows;
    assert!(matches!(rows, InstanceRows::Whole(r) if r.len() == 3));
    scene.apply(delta);
    assert_same_instances(&mut scene, &s);
}

/// The render scene holds the instances and placements a full extraction makes.
fn assert_same_instances(scene: &mut RenderScene, s: &Scene) {
    let full = RenderWorld::extract(&s.world);
    let mirror = scene.world();
    assert_eq!(mirror.instanced, full.instanced);
    let clusters = |w: &RenderWorld| -> Vec<Vec<concordia_render::InstanceCluster>> {
        w.instanced
            .iter()
            .map(|i| i.placed.as_ref().expect("placed").clusters().to_vec())
            .collect()
    };
    assert_eq!(
        clusters(mirror),
        clusters(&full),
        "placements updated in place"
    );
}

/// A square field of `side` × `side` tiles one unit apart around the origin.
fn square(side: usize) -> Vec<MeshInstance> {
    let half = side as f32 / 2.0;
    (0..side * side)
        .map(|k| {
            let (x, y) = ((k % side) as f32 - half, (k / side) as f32 - half);
            instance_trs(Vec3::new(x, y, 0.0), Quat::IDENTITY, Vec3::splat(0.5))
        })
        .collect()
}

/// A scene's frames through the engine's incremental path (`SceneCache` → `RenderScene`), as a
/// running game renders them.
struct Mirror {
    cache: SceneCache,
    scene: RenderScene,
}

impl Mirror {
    fn new() -> Self {
        Self {
            cache: SceneCache::default(),
            scene: RenderScene::default(),
        }
    }

    /// One frame of `s` (its changes sent and applied, then rendered); its CPU milliseconds.
    fn frame(&mut self, r: &mut concordia_render::Renderer, s: &mut Scene) -> f64 {
        let start = Instant::now();
        self.scene.apply(self.cache.update(&s.world));
        let request = concordia_render::RenderRequest {
            camera: None,
            view: None,
            width: W,
            height: H,
            overlays: None,
            view_mode: concordia_render::ViewMode::lit,
            debug: Vec::new(),
            rigs: Vec::new(),
            ui: Default::default(),
        };
        r.render(self.scene.world(), &mut s.assets, &request)
            .expect("render");
        start.elapsed().as_secs_f64() * 1e3
    }

    /// The median CPU frame of `frames` frames after 4 warm-up frames, editing with `edit`
    /// before each.
    fn median(
        &mut self,
        r: &mut concordia_render::Renderer,
        s: &mut Scene,
        frames: usize,
        edit: &mut dyn FnMut(&mut Scene, usize),
    ) -> f64 {
        let mut ms: Vec<f64> = (0..frames + 4)
            .map(|k| {
                edit(s, k);
                self.frame(r, s)
            })
            .skip(4)
            .collect();
        ms.sort_by(f64::total_cmp);
        ms[ms.len() / 2]
    }
}

/// 100,489 instances with 24 in view cost a CPU frame like the 24 alone (release): within
/// 8 ms or 3 × theirs, whichever is looser, with nothing per instance for culled clusters (also
/// while an edit moves a cluster's worth of instances each frame); the GPU frame stays within a
/// few times theirs.
#[test]
#[cfg_attr(debug_assertions, ignore = "release only: just perf-smoke")]
fn perf_smoke_100k_culled_instances_stay_bounded() {
    let Some(mut r) = renderer() else { return };
    let material = read_material(TINTED).unwrap();
    let all = square(317);
    let in_view: Vec<MeshInstance> = all
        .iter()
        .filter(|i| {
            let t = i.transform.translation;
            t.x.abs() <= 3.25 && t.y.abs() <= 1.75
        })
        .copied()
        .collect();
    let (mut big, id) = field(material.clone(), grid(1), &all, false);
    let (mut small, _) = field(material, grid(1), &in_view, false);
    let still = &mut |_: &mut Scene, _: usize| {};
    let alone = Mirror::new().median(&mut r, &mut small, 16, still);
    let mut mirror = Mirror::new();
    let ms = mirror.median(&mut r, &mut big, 16, still);
    let stats = r.stats();
    assert_eq!(stats.instances.instances, 100_489);
    assert_eq!(stats.draws, in_view.len(), "{stats:?}");
    assert_eq!(stats.culled, 100_489 - in_view.len(), "{stats:?}");
    assert!(stats.instances.clusters_culled > 1500, "{stats:?}");
    assert!(
        stats.instances.expanded < 1000,
        "only the clusters in view become draws: {stats:?}"
    );
    // A far cluster's worth of instances moves every frame (a partial edit, off screen).
    let moving = &mut |s: &mut Scene, k: usize| {
        let m = s.world.get_mut::<InstancedMesh>(id).unwrap();
        let mut moved = m.instances[50_000..50_064].to_vec();
        moved
            .iter_mut()
            .for_each(|i| i.transform.translation.z = (k % 2) as f32 * 0.1);
        m.set(50_000, &moved).unwrap();
    };
    let edited = mirror.median(&mut r, &mut big, 16, moving);
    eprintln!(
        "CPU frame: {alone:.2} ms with the {} in view alone, {ms:.2} ms with 100k ({edited:.2} ms editing 64 a frame)",
        in_view.len()
    );
    let bound = 8.0_f64.max(3.0 * alone);
    assert!(
        ms <= bound,
        "100k culled instances: {ms:.2} ms > {bound:.2} ms"
    );
    assert!(
        edited <= bound,
        "100k with 64 edited a frame: {edited:.2} ms > {bound:.2} ms"
    );
    if !r.device().caps().timestamp_granularity.times_passes() {
        return;
    }
    r.set_perf_mode(true);
    let without = common::median_pass_times(&mut r, &mut small, (1280, 720), 20);
    let with = common::median_pass_times(&mut r, &mut big, (1280, 720), 20);
    let (a, b) = (without["frame"], with["frame"]);
    eprintln!(
        "GPU frame: {a:.3} ms with the {} in view alone, {b:.3} ms with 100k",
        in_view.len()
    );
    assert!(
        b <= a * 4.0 + 4.0,
        "100k culled instances cost {b:.3} ms against {a:.3} ms"
    );
}

/// Clusters outside the view still become draws when the sun's shadows may fall from them into
/// it (upwind), and not when they can't (downwind).
#[test]
fn clusters_off_screen_cast_their_shadows_into_view() {
    let Some(mut r) = renderer() else { return };
    let material = read_material(TINTED).unwrap();
    let at = |x: f32| instance_trs(Vec3::new(x, 0.0, 0.0), Quat::IDENTITY, Vec3::splat(0.2));
    let tiles: Vec<MeshInstance> = [0.0, 10.0, -10.0]
        .into_iter()
        .flat_map(|x| std::iter::repeat_n(at(x), CLUSTER_SIZE))
        .collect();
    let (mut s, id) = field(material, grid(1), &tiles, false);
    s.world.get_mut::<InstancedMesh>(id).unwrap().cast_shadows = true;
    let travelling = Vec3::NEG_X;
    let sun = s.entity(
        Vec3::ZERO,
        Quat::from_rotation_arc(Vec3::NEG_Z, travelling),
        Vec3::ONE,
    );
    let light = concordia_render::DirectionalLight {
        shadows: Some(concordia_render::shadow::CascadeSettings::default()),
        ..Default::default()
    };
    s.world.insert(sun, light).unwrap();
    s.render(&mut r, W, H);
    let stats = r.stats();
    assert_eq!(stats.instances.clusters, 3);
    assert_eq!(
        stats.instances.expanded,
        2 * CLUSTER_SIZE as u64,
        "in view and upwind: {stats:?}"
    );
    assert_eq!(stats.instances.clusters_culled, 1, "downwind: {stats:?}");
    assert_eq!(
        stats.draws, CLUSTER_SIZE,
        "only the cluster in view is seen: {stats:?}"
    );
    assert_eq!(stats.culled, 2 * CLUSTER_SIZE, "{stats:?}");
}
