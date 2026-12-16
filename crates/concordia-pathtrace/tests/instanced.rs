//! Instanced meshes in the path tracer (M21 21.11, ADR-0386): both tracers see every instance of
//! an `InstancedMesh` (one shared mesh), shade each with its colour (times the vertex colour) and
//! custom data as the renderer's oracle does, and draw what the same instances draw as entities
//! of their own; instances past the visible count are left out.

mod common;

use std::collections::BTreeMap;

use concordia_assets::{
    AssetRef, AssetSource, InstancedMesh, Material, MaterialParams, MeshData, MeshInstance,
    MeshRenderer, TextureData, instance_trs, read_material,
};
use concordia_core::id::DeterministicIdGen;
use concordia_core::math::{Quat, Vec3};
use concordia_pathtrace::{Backend, HdrImage, Settings, View, render, scene_from_world};
use concordia_render_types::{Camera, Projection, Tonemap};
use concordia_scene::builtin::Transform;
use concordia_terra::World;

/// The image is `W` × `W` over the 2 × 2 square around the origin.
const W: u32 = 16;

/// Unlit white whose colour is the vertex colour plus the instance's custom data.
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

fn quad_ref() -> AssetRef {
    "asset:0193a1c2-7e40-7000-8000-0000000011a1"
        .parse()
        .unwrap()
}

fn tinted_ref() -> AssetRef {
    "asset:0193a1c2-7e40-7000-8000-0000000011a2"
        .parse()
        .unwrap()
}

/// A 2 × 2 square in the XZ plane facing +Y.
fn quad() -> MeshData {
    MeshData {
        positions: vec![
            [-1.0, 0.0, -1.0],
            [1.0, 0.0, -1.0],
            [1.0, 0.0, 1.0],
            [-1.0, 0.0, 1.0],
        ],
        normals: vec![[0.0, 1.0, 0.0]; 4],
        uv0: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        indices: vec![0, 2, 1, 0, 3, 2],
        ..MeshData::default()
    }
}

/// The quad and the tinted material.
struct Assets(BTreeMap<AssetRef, Material>);

impl AssetSource for Assets {
    fn mesh(&mut self, r: &AssetRef) -> Result<MeshData, String> {
        (r == &quad_ref())
            .then(quad)
            .ok_or_else(|| format!("{r} is not loaded"))
    }
    fn material(&mut self, r: &AssetRef) -> Result<Material, String> {
        self.0
            .get(r)
            .cloned()
            .ok_or_else(|| format!("{r} is not loaded"))
    }
    fn texture(&mut self, r: &AssetRef) -> Result<TextureData, String> {
        Err(format!("{r} is not loaded"))
    }
}

fn assets() -> Assets {
    Assets(BTreeMap::from([(
        tinted_ref(),
        read_material(TINTED).unwrap(),
    )]))
}

/// Four tiles 0.8 across at (±0.5, 0, ±0.5), each its own colour and custom data.
fn tiles() -> Vec<MeshInstance> {
    let mut out = Vec::new();
    for (k, (x, z)) in [(-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)]
        .into_iter()
        .enumerate()
    {
        let mut i = instance_trs(Vec3::new(x, 0.0, z), Quat::IDENTITY, Vec3::splat(0.4));
        let k = k as f32;
        i.color = [0.2 + 0.2 * k, 0.6 - 0.1 * k, 0.3, 1.0];
        i.custom = [0.0, 0.05 * k, 0.1, 0.0];
        out.push(i);
    }
    out
}

/// A world of `instances` as one `InstancedMesh` drawing `visible` of them (or, `separate`, as
/// an entity each), seen from above.
fn world(instances: &[MeshInstance], visible: Option<u32>, separate: bool) -> World {
    let mut world = World::new();
    let mut ids = DeterministicIdGen::new(5);
    let mut at = |world: &mut World, t: Transform| {
        let id = world.spawn(&mut ids).unwrap();
        world.insert(id, t).unwrap();
        id
    };
    match separate {
        false => {
            let id = at(&mut world, Transform::default());
            let mut m = InstancedMesh::new(quad_ref(), tinted_ref(), instances.to_vec());
            m.visible = visible;
            world.insert(id, m).unwrap();
        }
        true => {
            for i in instances {
                let id = at(&mut world, i.transform);
                let r = MeshRenderer {
                    mesh: quad_ref(),
                    material: tinted_ref(),
                    ..Default::default()
                };
                world.insert(id, r).unwrap();
                let params = MaterialParams {
                    custom: i.custom,
                    ..MaterialParams::default()
                };
                world.insert(id, params).unwrap();
            }
        }
    }
    let down = Transform {
        translation: Vec3::new(0.0, 5.0, 0.0),
        rotation: Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2),
        scale: Vec3::ONE,
    };
    let camera = at(&mut world, down);
    let lens = Camera {
        projection: Projection::Orthographic {
            height: 2.0,
            near: 0.01,
            far: 100.0,
        },
        exposure_ev100: (1.0f32 / 1.2).log2(),
        tonemap: Tonemap::Linear,
        ..Camera::default()
    };
    world.insert(camera, lens).unwrap();
    world
}

fn settings() -> Settings {
    Settings {
        width: W,
        height: W,
        spp: 1,
        seed: 3,
        max_bounces: 2,
        threads: None,
        firefly_cap: None,
        light: concordia_pathtrace::LightPaths::All,
    }
}

fn traced(world: &World, backend: &Backend) -> HdrImage {
    let scene = scene_from_world(world, &mut assets(), &View::Camera(None)).unwrap();
    render(&scene, &settings(), backend).unwrap()
}

/// The pixel over world point (x, 0, z): image right is +X, image down is +Z.
fn pixel(image: &HdrImage, x: f32, z: f32) -> Vec3 {
    let i = (((x + 1.0) / 2.0) * W as f32) as u32;
    let j = (((z + 1.0) / 2.0) * W as f32) as u32;
    Vec3::from_array(image.pixels[(j * W + i) as usize])
}

fn near(got: Vec3, want: Vec3, what: &str) {
    assert!(
        (got - want).abs().max_element() <= 2e-3,
        "{what}: got {got}, want {want}"
    );
}

#[test]
fn both_tracers_see_every_instance_with_its_colour_and_custom_data() {
    let field = tiles();
    let scene = scene_from_world(
        &world(&field, None, false),
        &mut assets(),
        &View::Camera(None),
    )
    .unwrap();
    assert_eq!(scene.accel.instances().len(), 4);
    assert_eq!(scene.accel.meshes().len(), 1, "one shared mesh");
    let white: Vec<MeshInstance> = field
        .iter()
        .map(|i| MeshInstance {
            color: [1.0; 4],
            ..*i
        })
        .collect();
    for (name, backend) in common::backends() {
        let image = traced(&world(&field, None, false), &backend);
        for (k, i) in field.iter().enumerate() {
            let t = i.transform.translation;
            // The oracle's unlit colour: vertex colour (white × the instance's) plus custom.
            let want = Vec3::from_slice(&i.color[..3]) + Vec3::from_slice(&i.custom[..3]);
            near(
                pixel(&image, t.x, t.z),
                want,
                &format!("{name}: instance {k}"),
            );
        }
        let one = traced(&world(&white, None, false), &backend);
        let apart = traced(&world(&white, None, true), &backend);
        for (p, (a, b)) in one.pixels.iter().zip(&apart.pixels).enumerate() {
            near(
                Vec3::from_array(*a),
                Vec3::from_array(*b),
                &format!("{name}: pixel {p}"),
            );
        }
        let limited = traced(&world(&field, Some(2), false), &backend);
        near(
            pixel(&limited, 0.5, -0.5),
            pixel(&image, 0.5, -0.5),
            &format!("{name}: drawn"),
        );
        near(
            pixel(&limited, 0.5, 0.5),
            pixel(&image, 0.0, 0.0),
            &format!("{name}: instance 3 past the visible count"),
        );
    }
}
