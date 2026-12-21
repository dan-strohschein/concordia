//! M21 21.22: a Niagara-style GDScript particle addon's system node maps by its resources (a
//! system of emitters, each a spawner, module stacks and a renderer) onto a Sparx effect with
//! one emitter each, instead of becoming a script to translate. The fixtures are hand-written
//! from the addon's resource schema; the addon's scripts need not be present.

use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;
use concordia_sparx::format::{Blend, Facing, Orient, RendererDesc, SimSpace, SpawnRule, Value};
use concordia_sparx::reference::{ReferenceRun, ReferenceSim, simulate};

use crate::engine::*;
use crate::support::*;

const SCENE: &str = r#"[gd_scene load_steps=3 format=3]

[ext_resource type="Script" path="res://addons/nova/core/nova_system_node.gd" id="1_node"]
[ext_resource type="Resource" path="res://vfx/burst.tres" id="2_sys"]

[node name="Fx" type="Node3D"]

[node name="Burst" type="Node3D" parent="."]
script = ExtResource("1_node")
system = ExtResource("2_sys")
autoplay = true
preview_in_editor = false
"#;

/// Four emitters: sparks (a sprite flipbook from a ring, drawn colours), smoke (a delayed,
/// local rate with per-axis sizes, noise and a vortex), debris (a looping single burst of
/// meshes bouncing on a plane) and a trail following the sparks.
const SYSTEM: &str = r#"[gd_resource type="Resource" script_class="NovaSystem" load_steps=30 format=3]

[ext_resource type="Script" path="res://addons/nova/core/nova_system.gd" id="1_sys"]
[ext_resource type="Script" path="res://addons/nova/core/nova_emitter.gd" id="2_em"]
[ext_resource type="Script" path="res://addons/nova/spawners/spawn_burst.gd" id="3_burst"]
[ext_resource type="Script" path="res://addons/nova/spawners/spawn_rate.gd" id="4_rate"]
[ext_resource type="Script" path="res://addons/nova/spawners/spawn_from_location_events.gd" id="5_events"]
[ext_resource type="Script" path="res://addons/nova/modules/spawn/initialize_particle.gd" id="6_init"]
[ext_resource type="Script" path="res://addons/nova/modules/spawn/shape_location.gd" id="7_shape"]
[ext_resource type="Script" path="res://addons/nova/modules/spawn/add_velocity.gd" id="8_vel"]
[ext_resource type="Script" path="res://addons/nova/modules/spawn/add_velocity_from_point.gd" id="9_point"]
[ext_resource type="Script" path="res://addons/nova/modules/update/gravity_force.gd" id="10_grav"]
[ext_resource type="Script" path="res://addons/nova/modules/update/drag.gd" id="11_drag"]
[ext_resource type="Script" path="res://addons/nova/modules/update/color_over_life.gd" id="12_col"]
[ext_resource type="Script" path="res://addons/nova/modules/update/scale_color.gd" id="13_scol"]
[ext_resource type="Script" path="res://addons/nova/modules/update/sprite_rotation_rate.gd" id="14_spin"]
[ext_resource type="Script" path="res://addons/nova/modules/update/sub_uv_animation.gd" id="15_uv"]
[ext_resource type="Script" path="res://addons/nova/modules/update/curl_noise_force.gd" id="16_curl"]
[ext_resource type="Script" path="res://addons/nova/modules/update/vortex_force.gd" id="17_vortex"]
[ext_resource type="Script" path="res://addons/nova/modules/update/scale_over_life.gd" id="18_size"]
[ext_resource type="Script" path="res://addons/nova/modules/update/dynamic_material_parameters.gd" id="19_dyn"]
[ext_resource type="Script" path="res://addons/nova/modules/update/point_attraction_force.gd" id="20_attr"]
[ext_resource type="Script" path="res://addons/nova/modules/update/collision_plane.gd" id="21_plane"]
[ext_resource type="Script" path="res://addons/nova/modules/update/scale_velocity.gd" id="22_svel"]
[ext_resource type="Script" path="res://addons/nova/renderers/sprite_renderer.gd" id="23_sprite"]
[ext_resource type="Script" path="res://addons/nova/renderers/mesh_renderer.gd" id="24_mesh"]
[ext_resource type="Script" path="res://addons/nova/renderers/ribbon_renderer.gd" id="25_ribbon"]

[sub_resource type="Resource" id="Resource_sparks_spawner"]
script = ExtResource("3_burst")
count = 12

[sub_resource type="Resource" id="Resource_sparks_init"]
script = ExtResource("6_init")
lifetime_min = 0.5
lifetime_max = 1.0
color = Color(1, 0.5, 0, 1)
randomize_color = true
color_b = Color(1, 1, 0, 1)
size_min = 0.1
size_max = 0.2
rotation_min_degrees = -30.0
rotation_max_degrees = 30.0

[sub_resource type="Resource" id="Resource_sparks_shape"]
script = ExtResource("7_shape")
shape = 4
radius = 1.0
ring_thickness = 0.2
arc_start = 0.25
arc_end = 0.75

[sub_resource type="Resource" id="Resource_sparks_vel"]
script = ExtResource("8_vel")
cone_angle = 30.0
speed_min = 2.0
speed_max = 4.0

[sub_resource type="Resource" id="Resource_sparks_grav"]
script = ExtResource("10_grav")

[sub_resource type="Resource" id="Resource_sparks_drag"]
script = ExtResource("11_drag")
drag = 0.5

[sub_resource type="Gradient" id="Gradient_sparks"]
offsets = PackedFloat32Array(0, 1)
colors = PackedColorArray(1, 1, 1, 1, 1, 1, 1, 0.5)

[sub_resource type="Resource" id="Resource_sparks_col"]
script = ExtResource("12_col")
gradient = SubResource("Gradient_sparks")

[sub_resource type="Curve" id="Curve_fade"]
_data = [Vector2(0, 1), 0.0, 0.0, 0, 0, Vector2(1, 0), 0.0, 0.0, 0, 0]
point_count = 2

[sub_resource type="Resource" id="Resource_sparks_scol"]
script = ExtResource("13_scol")
alpha_curve = SubResource("Curve_fade")
rgb_scale = 2.0

[sub_resource type="Resource" id="Resource_sparks_spin"]
script = ExtResource("14_spin")
rate_min_degrees = 90.0
rate_max_degrees = 180.0

[sub_resource type="Resource" id="Resource_sparks_uv"]
script = ExtResource("15_uv")
mode = 2

[sub_resource type="StandardMaterial3D" id="StandardMaterial3D_glow"]
transparency = 1
shading_mode = 0

[sub_resource type="Resource" id="Resource_sparks_draw"]
script = ExtResource("23_sprite")
custom_material = SubResource("StandardMaterial3D_glow")
h_frames = 2
v_frames = 2
blend_mode = 1
facing = 3
alignment_vector = Vector3(0, 1, 0)
soft_particle_distance = 0.3

[sub_resource type="Resource" id="Resource_sparks"]
script = ExtResource("2_em")
emitter_name = "Sparks"
spawner = SubResource("Resource_sparks_spawner")
spawn_modules = Array[Resource]([SubResource("Resource_sparks_init"), SubResource("Resource_sparks_shape"), SubResource("Resource_sparks_vel")])
update_modules = Array[Resource]([SubResource("Resource_sparks_grav"), SubResource("Resource_sparks_drag"), SubResource("Resource_sparks_col"), SubResource("Resource_sparks_scol"), SubResource("Resource_sparks_spin"), SubResource("Resource_sparks_uv")])
renderer = SubResource("Resource_sparks_draw")

[sub_resource type="Resource" id="Resource_smoke_spawner"]
script = ExtResource("4_rate")
rate = 10.0
duration = 2.0

[sub_resource type="Resource" id="Resource_smoke_init"]
script = ExtResource("6_init")
lifetime_min = 2.0
lifetime_max = 2.0
set_color = false
size_per_axis = true
size_axes_min = Vector3(0.5, 1, 0.5)
size_axes_max = Vector3(1, 2, 1)

[sub_resource type="Resource" id="Resource_smoke_shape"]
script = ExtResource("7_shape")
shape = 2
box_size = Vector3(2, 1, 2)

[sub_resource type="Resource" id="Resource_smoke_vel"]
script = ExtResource("8_vel")
mode = 1
velocity_min = Vector3(-1, 0, -1)
velocity_max = Vector3(1, 2, 1)

[sub_resource type="Resource" id="Resource_smoke_curl"]
script = ExtResource("16_curl")
strength = 2.0
frequency = 0.5
pan_velocity = Vector3(0, 1, 0)

[sub_resource type="Resource" id="Resource_smoke_vortex"]
script = ExtResource("17_vortex")
strength = 3.0
pull = 1.0

[sub_resource type="Curve" id="Curve_grow"]
_data = [Vector2(0, 0.5), 0.0, 0.0, 0, 0, Vector2(1, 1), 0.0, 0.0, 0, 0]
point_count = 2

[sub_resource type="Resource" id="Resource_smoke_size"]
script = ExtResource("18_size")
mode = 1
curve_x = SubResource("Curve_grow")
multiplier = 2.0

[sub_resource type="Resource" id="Resource_smoke_dyn"]
script = ExtResource("19_dyn")
write_param_1 = true
param_1 = 0.5
write_color_multiplier = true
color_multiplier = 3.0

[sub_resource type="Resource" id="Resource_smoke_draw"]
script = ExtResource("23_sprite")
custom_material = SubResource("StandardMaterial3D_glow")
facing = 1

[sub_resource type="Resource" id="Resource_smoke"]
script = ExtResource("2_em")
emitter_name = "Smoke"
spawner = SubResource("Resource_smoke_spawner")
local_space = true
start_delay = 0.5
spawn_modules = Array[Resource]([SubResource("Resource_smoke_init"), SubResource("Resource_smoke_shape"), SubResource("Resource_smoke_vel")])
update_modules = Array[Resource]([SubResource("Resource_smoke_curl"), SubResource("Resource_smoke_vortex"), SubResource("Resource_smoke_size"), SubResource("Resource_smoke_dyn")])
renderer = SubResource("Resource_smoke_draw")

[sub_resource type="Resource" id="Resource_debris_spawner"]
script = ExtResource("3_burst")
count = 1
loop = true
interval = 0.25

[sub_resource type="Resource" id="Resource_debris_init"]
script = ExtResource("6_init")
lifetime_min = 1.0
lifetime_max = 1.0

[sub_resource type="Resource" id="Resource_debris_shape"]
script = ExtResource("7_shape")
shape = 3
radius = 0.5
height = 1.0

[sub_resource type="Resource" id="Resource_debris_point"]
script = ExtResource("9_point")
origin = Vector3(0, -1, 0)
speed_min = 1.0
speed_max = 2.0

[sub_resource type="Resource" id="Resource_debris_attr"]
script = ExtResource("20_attr")
attractor_position = Vector3(0, 2, 0)
strength = 4.0
falloff_radius = 3.0

[sub_resource type="Resource" id="Resource_debris_plane"]
script = ExtResource("21_plane")
height = -0.5
restitution = 0.5
radius_scale = 0.0

[sub_resource type="Resource" id="Resource_debris_svel"]
script = ExtResource("22_svel")
scale = Vector3(1, 0.5, 1)

[sub_resource type="BoxMesh" id="BoxMesh_chip"]
size = Vector3(0.1, 0.1, 0.1)

[sub_resource type="Resource" id="Resource_debris_draw"]
script = ExtResource("24_mesh")
mesh = SubResource("BoxMesh_chip")
blend_mode = 0
mesh_scale = Vector3(2, 2, 2)

[sub_resource type="Resource" id="Resource_debris"]
script = ExtResource("2_em")
emitter_name = "Debris"
spawner = SubResource("Resource_debris_spawner")
spawn_modules = Array[Resource]([SubResource("Resource_debris_init"), SubResource("Resource_debris_shape"), SubResource("Resource_debris_point")])
update_modules = Array[Resource]([SubResource("Resource_debris_attr"), SubResource("Resource_debris_plane"), SubResource("Resource_debris_svel")])
renderer = SubResource("Resource_debris_draw")

[sub_resource type="Resource" id="Resource_trail_spawner"]
script = ExtResource("5_events")
source_emitter = "Sparks"

[sub_resource type="Resource" id="Resource_trail_draw"]
script = ExtResource("25_ribbon")

[sub_resource type="Resource" id="Resource_trail"]
script = ExtResource("2_em")
emitter_name = "Trail"
spawner = SubResource("Resource_trail_spawner")
renderer = SubResource("Resource_trail_draw")

[resource]
script = ExtResource("1_sys")
emitters = Array[ExtResource("2_em")]([SubResource("Resource_sparks"), SubResource("Resource_smoke"), SubResource("Resource_debris"), SubResource("Resource_trail")])
"#;

fn nova_project() -> Project {
    let p = Project::new();
    p.write("scenes/burst.tscn", SCENE);
    p.write("vfx/burst.tres", SYSTEM);
    p
}

/// The node's particle system.
fn system(doc: &IxDocument) -> &IxParticleSystem {
    let burst = node(scene(doc, "scenes/burst.tscn"), "Burst");
    match component(burst, "ParticleSystem") {
        IxComponent::ParticleSystem(s) => s,
        _ => unreachable!(),
    }
}

fn emitter<'s>(s: &'s IxParticleSystem, name: &str) -> &'s IxParticles {
    s.emitters
        .iter()
        .find(|e| e.name == name)
        .unwrap_or_else(|| panic!("no emitter {name}"))
}

/// The node is not a script to translate: its system's emitters map, the trail too.
#[test]
fn nova_system_node_maps_to_a_particle_system_not_a_script() {
    let p = nova_project();
    let doc = p.read();
    let burst = node(scene(&doc, "scenes/burst.tscn"), "Burst");
    assert!(
        !burst
            .components
            .iter()
            .any(|c| matches!(c, IxComponent::Script(_))),
        "the system node's script is mapped, not translated"
    );
    let s = system(&doc);
    assert!(s.playing);
    let names: Vec<&str> = s.emitters.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["Sparks", "Smoke", "Debris", "Trail"]);
    let entries = &doc.report.entries;
    assert!(
        !entries
            .iter()
            .any(|e| e.severity == Severity::NeedsAgent && e.source_ref.object == "Burst"),
        "nothing about the node needs an agent"
    );
    // M21 21.51: the trail spawns at the sparks' particles and draws as a ribbon.
    let trail = emitter(s, "Trail");
    assert_eq!(
        trail.spawn,
        Some(IxSpawn::FromEmitter {
            emitter: "Sparks".into(),
            count: 1,
            on: IxSpawnEvent::Location
        })
    );
    assert!(trail.trail.is_some());
}

/// The burst, a ring, a cone, drawn colours and sizes, gravity, drag, colour curves, spin, random
/// flipbook cells and an aligned, soft, blended sprite.
#[test]
fn nova_spawn_modules_and_sprite_renderer_map() {
    let doc = nova_project().read();
    let e = emitter(system(&doc), "Sparks");
    assert_eq!(
        e.spawn,
        Some(IxSpawn::Burst {
            count: 12,
            every: None,
            most: None
        })
    );
    assert_eq!(e.amount, 12);
    assert_eq!(e.lifetime, 1.0);
    assert!((e.lifetime_randomness - 0.5).abs() < 1e-9);
    assert!(
        (e.color[1] - linear_channel(0.5)).abs() < 1e-6,
        "{:?}",
        e.color
    );
    assert_eq!([e.color[0], e.color[2], e.color[3]], [1.0, 0.0, 1.0]);
    assert_eq!(e.color_alt, Some([1.0, 1.0, 0.0, 1.0]));
    assert_eq!(e.scale, [0.1, 0.2]);
    assert_eq!(e.scale_axes, Some([[1.0; 3]; 2]));
    assert_eq!(e.angle_deg, [-30.0, 30.0]);
    let IxEmission::Ring {
        radius,
        inner_radius,
        height,
        axis,
        ..
    } = &e.emission
    else {
        panic!("{:?}", e.emission)
    };
    assert!((radius - 1.1).abs() < 1e-9 && (inner_radius - 0.9).abs() < 1e-9);
    assert_eq!(*height, 0.0);
    assert!((axis[1] - 1.0).abs() < 1e-9, "{axis:?}");
    assert_eq!(
        (e.direction, e.spread_deg, e.speed),
        ([0.0, 1.0, 0.0], 30.0, [2.0, 4.0])
    );
    assert_eq!(e.gravity, [0.0, -9.8, 0.0]);
    assert_eq!(e.damping, [0.5, 0.5]);
    assert_eq!(e.spin_deg, [90.0, 180.0]);
    // Colour factors multiply: the gradient's alpha 1 → 0.5, the alpha curve 1 → 0, RGB × 2.
    let first = &e.color_ramp[0];
    let last = e.color_ramp.last().unwrap();
    assert_eq!((first.offset, first.color), (0.0, [2.0, 2.0, 2.0, 1.0]));
    assert_eq!(last.offset, 1.0);
    assert!(last.color[3].abs() < 1e-9 && (last.color[0] - 2.0).abs() < 1e-9);
    let flipbook = e.flipbook.as_ref().unwrap();
    assert_eq!((flipbook.columns, flipbook.rows), (2, 2));
    assert_eq!(flipbook.frames, IxFrames::Random);
    assert_eq!(e.blend, Some(IxAlphaMode::Blend));
    assert_eq!(e.unlit, Some(true));
    assert_eq!(e.facing_axis, Some([0.0, 1.0, 0.0]));
    assert!((e.soft_fade - 0.3).abs() < 1e-9);
    assert!(
        e.material
            .as_ref()
            .unwrap()
            .as_str()
            .ends_with("StandardMaterial3D_glow")
    );
}

/// A delayed, local rate; per-axis sizes and curves; a per-axis velocity box; noise, a vortex
/// and the colour multiplier; the free material parameter becomes custom data.
#[test]
fn nova_rate_noise_vortex_and_per_axis_scale_map() {
    let doc = nova_project().read();
    let e = emitter(system(&doc), "Smoke");
    assert_eq!(
        e.spawn,
        Some(IxSpawn::Rate {
            per_second: 10.0,
            duration: Some(2.0)
        })
    );
    assert_eq!(e.amount, 21, "10/s over a 2 s life, plus one");
    assert!(e.local_coords);
    assert_eq!(e.delay, 0.5);
    assert_eq!(e.color, [1.0; 4], "no spawn colour");
    assert_eq!(e.scale, [1.0, 1.0]);
    assert_eq!(e.scale_axes, Some([[0.5, 1.0, 0.5], [1.0, 2.0, 1.0]]));
    assert_eq!(
        e.emission,
        IxEmission::Box {
            offset: [0.0; 3],
            half_extents: [1.0, 0.5, 1.0]
        }
    );
    assert_eq!(e.velocity_box, Some([[-1.0, 0.0, -1.0], [1.0, 2.0, 1.0]]));
    assert_eq!(e.speed, [0.0; 2], "no cone");
    let t = e.turbulence.as_ref().unwrap();
    assert_eq!((t.strength, t.scale, t.speed), (2.0, 2.0, [0.0, 2.0, 0.0]));
    assert_eq!(
        e.forces,
        [IxParticleForce::Vortex {
            center: [0.0; 3],
            axis: [0.0, 1.0, 0.0],
            strength: 3.0,
            pull: 1.0
        }]
    );
    // X follows the curve 0.5 → 1 times 2; Y and Z only the multiplier.
    assert_eq!(e.scale_curve_axes.first(), Some(&[0.0, 1.0, 2.0, 2.0]));
    assert_eq!(e.scale_curve_axes.last(), Some(&[1.0, 2.0, 2.0, 2.0]));
    assert_eq!(e.color_ramp[0].color, [3.0, 3.0, 3.0, 1.0]);
    assert!(e.align_velocity);
    assert_eq!(e.blend, Some(IxAlphaMode::Additive));
    // Parameter 1 reaches the material as custom data .z (M21 21.47); .w keeps the default.
    let params = e.material_params.as_ref().expect("the parameters are kept");
    assert_eq!(params.channels[2], [[0.0, 0.5]]);
    assert_eq!(params.channels[3], [[0.0, 0.0]]);
    assert!(params.life_channels);
}

/// A looping single burst, a cylinder, speed from a point, an attractor and a plane, a
/// primitive mesh scaled up and the velocity rescaled.
#[test]
fn nova_looping_burst_forces_and_mesh_renderer_map() {
    let doc = nova_project().read();
    let e = emitter(system(&doc), "Debris");
    assert_eq!(
        e.spawn,
        Some(IxSpawn::Burst {
            count: 1,
            every: Some(1.0),
            most: None
        }),
        "the period is at least the lifetime"
    );
    assert_eq!(
        e.emission,
        IxEmission::Ring {
            offset: [0.0; 3],
            axis: [0.0, 1.0, 0.0],
            radius: 0.5,
            inner_radius: 0.0,
            height: 1.0,
            arc: None,
        }
    );
    assert_eq!(
        e.velocity_from,
        Some(IxPointVelocity {
            origin: [0.0, -1.0, 0.0],
            speed: [1.0, 2.0]
        })
    );
    assert_eq!(
        e.forces,
        [
            IxParticleForce::Attractor {
                target: [0.0, 2.0, 0.0],
                strength: 4.0,
                radius: 3.0
            },
            IxParticleForce::Plane {
                origin: [0.0, -0.5, 0.0],
                normal: [0.0, 1.0, 0.0],
                restitution: 0.5,
                friction: 0.5,
                size_reach: 0.0,
                kill: false
            }
        ]
    );
    assert!(e.mesh.is_some(), "the box mesh is data the importer reads");
    assert_eq!(e.blend, Some(IxAlphaMode::Opaque));
    assert_eq!(
        e.scale,
        [0.1, 0.1],
        "the mesh scale is the pose's (M21 21.47)"
    );
    let pose = e.mesh_pose.as_ref().expect("a mesh pose");
    assert_eq!(pose.scale, [2.0; 3]);
    assert_eq!(pose.rotation, [0.0, 0.0, 0.0, 1.0]);
    assert_eq!(pose.spin_axis, [0.0, 0.0, 1.0]);
    let v = e
        .velocity_scale
        .as_ref()
        .expect("the velocity rescaling maps");
    assert_eq!(v.scale, [1.0, 0.5, 1.0]);
    assert!(v.curve.is_empty());
}

/// End to end: the system lowers to one effect with three emitters built from Sparx's
/// built-ins, which validates and simulates.
#[test]
fn nova_effect_lowers_and_simulates() {
    let p = nova_project();
    let doc = p.read();
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let s = read_scene(&plan, "burst");
    let (vfx, effect) = effect_of(&plan, &s, "Burst");
    assert!(vfx.playing);
    let names: Vec<&str> = effect.emitters.keys().map(String::as_str).collect();
    assert_eq!(names, ["Debris", "Smoke", "Sparks", "Trail"]);
    let trail = &effect.emitters["Trail"];
    assert_eq!(
        trail.spawn,
        [SpawnRule::FromParticles {
            emitter: "Sparks".into(),
            count: 1,
            on: Default::default()
        }]
    );
    assert!(matches!(trail.renderers[0], RendererDesc::Ribbon { .. }));

    let sparks = &effect.emitters["Sparks"];
    assert_eq!(
        sparks.spawn,
        [SpawnRule::Burst {
            at: 0.0,
            count: 12,
            every: None,
            most: None
        }]
    );
    for m in ["init_color", "init_size", "init_frame", "init_rotation"] {
        has_module(&sparks.spawn_stack, m);
    }
    // M21 21.75: the ring spawns along its arc.
    let ring = sparks
        .spawn_stack
        .iter()
        .find(|m| m.module.ends_with("/spawn_ring"))
        .unwrap();
    assert_eq!(
        ring.args["arc"],
        concordia_sparx::format::ParamValue::Lit(concordia_sparx::format::Value::Float2([
            0.25, 0.75
        ]))
    );
    for m in ["scale_color", "rotate", "drag", "gravity"] {
        has_module(&sparks.update_stack, m);
    }
    let RendererDesc::Sprite {
        blend,
        facing,
        flipbook,
        soft_fade,
        ..
    } = &sparks.renderers[0]
    else {
        panic!()
    };
    assert_eq!(*blend, Blend::PremultipliedAlpha);
    assert_eq!(*facing, Facing::Axis([0.0, 1.0, 0.0]));
    assert_eq!(flipbook.map(|f| (f.columns, f.rows)), Some((2, 2)));
    assert_eq!(*soft_fade, Some(0.3));

    let smoke = &effect.emitters["Smoke"];
    assert_eq!(smoke.delay, Some(0.5));
    assert_eq!(smoke.duration, Some(2.0));
    assert_eq!(smoke.sim_space, SimSpace::Local);
    for m in ["init_velocity_box", "init_size"] {
        has_module(&smoke.spawn_stack, m);
    }
    for m in [
        "curl_noise_force",
        "vortex_force",
        "scale_size",
        "color_over_life",
    ] {
        has_module(&smoke.update_stack, m);
    }

    let debris = &effect.emitters["Debris"];
    assert_eq!(
        debris.spawn,
        [SpawnRule::Burst {
            at: 0.0,
            count: 1,
            every: Some(1.0),
            most: None
        }],
        "the burst repeats each period (M21 21.47)"
    );
    assert_eq!(
        debris.sim_space,
        SimSpace::World,
        "world particles stay in the world (M21 21.94)"
    );
    has_module(&debris.spawn_stack, "init_velocity_from_point");
    for m in ["point_attractor", "collide_plane"] {
        has_module(&debris.update_stack, m);
        let used = debris
            .update_stack
            .iter()
            .find(|u| u.module.ends_with(m))
            .unwrap();
        assert_eq!(
            used.args.get("follow"),
            Some(&concordia_sparx::format::ParamValue::Lit(
                concordia_sparx::format::Value::U32(1)
            )),
            "{m} follows the emitter's transform"
        );
    }
    // M21 21.75: an opaque mesh renderer draws opaque (`AlphaClip`).
    assert!(matches!(
        debris.renderers[0],
        RendererDesc::Mesh {
            blend: concordia_sparx::format::Blend::AlphaClip,
            ..
        }
    ));
    // M21 21.94: no longer reported (world particles, followed forces).
    assert!(
        !plan
            .report
            .entries
            .iter()
            .any(|e| e.feature == "local_coords"),
        "local_coords is exact"
    );

    // A third of a second in: the sparks burst, the smoke waits for its delay, the first debris.
    let set = simulate(&effect, &ReferenceRun::new(20)).expect("the effect simulates");
    let alive = |name: &str| set.emitters[name].counters.alive;
    assert_eq!(alive("Sparks"), 12);
    assert_eq!(alive("Smoke"), 0);
    assert_eq!(alive("Debris"), 1);
    assert_eq!(
        set.emitters["Trail"].counters.spawned,
        12 * 20,
        "a trail point at each spark every step"
    );
    for spark in &set.emitters["Sparks"].particles {
        let (Value::Float4(color), Value::Float4(base)) =
            (spark.attributes["color"], spark.attributes["base_color"])
        else {
            panic!()
        };
        assert!(color[0] > base[0], "RGB doubles: {color:?} from {base:?}");
        assert!(color[3] < base[3], "alpha fades: {color:?}");
    }
    let set = simulate(&effect, &ReferenceRun::new(60)).expect("the effect simulates");
    let smoke = set.emitters["Smoke"].counters.alive;
    assert!((4..=5).contains(&smoke), "10/s from 0.5 s: {smoke}");
}

fn has_module(stack: &[concordia_sparx::format::ModuleUse], name: &str) {
    let reference = format!("builtin:vfx-module/{name}");
    assert!(
        stack.iter().any(|m| m.module == reference),
        "no {name}: {:?}",
        stack.iter().map(|m| &m.module).collect::<Vec<_>>()
    );
}

/// An sRGB channel in linear light.
fn linear_channel(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// M21 21.47: a system with what Sparx newly expresses: a warmup, a partial sphere surface,
/// the velocity rescaled, a circle, a material parameter and a sized plane, a textured sprite
/// with a custom facing, a pivot and a sort order, and meshes turned, scaled and facing the
/// camera.
const PARITY: &str = r#"[gd_resource type="Resource" script_class="NovaSystem" load_steps=20 format=3]

[ext_resource type="Script" path="res://addons/nova/core/nova_system.gd" id="1_sys"]
[ext_resource type="Script" path="res://addons/nova/core/nova_emitter.gd" id="2_em"]
[ext_resource type="Script" path="res://addons/nova/spawners/spawn_rate.gd" id="3_rate"]
[ext_resource type="Script" path="res://addons/nova/spawners/spawn_burst.gd" id="4_burst"]
[ext_resource type="Script" path="res://addons/nova/modules/spawn/shape_location.gd" id="5_shape"]
[ext_resource type="Script" path="res://addons/nova/modules/update/scale_velocity.gd" id="6_svel"]
[ext_resource type="Script" path="res://addons/nova/modules/update/rotate_around_point.gd" id="7_orbit"]
[ext_resource type="Script" path="res://addons/nova/modules/update/dynamic_material_parameters.gd" id="8_dyn"]
[ext_resource type="Script" path="res://addons/nova/modules/update/collision_plane.gd" id="9_plane"]
[ext_resource type="Script" path="res://addons/nova/renderers/sprite_renderer.gd" id="10_sprite"]
[ext_resource type="Script" path="res://addons/nova/renderers/mesh_renderer.gd" id="11_mesh"]
[ext_resource type="Texture2D" path="res://vfx/dot.png" id="12_dot"]

[sub_resource type="Resource" id="Resource_glow_spawner"]
script = ExtResource("3_rate")
rate = 10.0

[sub_resource type="Resource" id="Resource_glow_shape"]
script = ExtResource("5_shape")
shape = 1
radius = 1.0
surface_only = true
sphere_coverage = Vector2(0.5, 0.25)

[sub_resource type="Curve" id="Curve_slow"]
_data = [Vector2(0, 1), 0.0, 0.0, 0, 0, Vector2(1, 0), 0.0, 0.0, 0, 0]
point_count = 2

[sub_resource type="Resource" id="Resource_glow_svel"]
script = ExtResource("6_svel")
scale = Vector3(2, 2, 2)
curve = SubResource("Curve_slow")

[sub_resource type="Resource" id="Resource_glow_orbit"]
script = ExtResource("7_orbit")
radius = 2.0
rate = 0.5
phase = 0.25
x_axis = Vector3(2, 0, 0)
y_axis = Vector3(0, 0, 1)

[sub_resource type="Resource" id="Resource_glow_dyn"]
script = ExtResource("8_dyn")
write_param_2 = true
param_2 = 3.0

[sub_resource type="Resource" id="Resource_glow_plane"]
script = ExtResource("9_plane")
radius_scale = 0.5

[sub_resource type="Resource" id="Resource_glow_draw"]
script = ExtResource("10_sprite")
texture = ExtResource("12_dot")
facing = 2
alignment_vector = Vector3(0, 1, 0)
facing_vector = Vector3(1, 0, 0)
pivot = Vector2(0.5, 1)
sort_order = 3
dynamic_param_defaults = Vector2(0.25, 0.5)

[sub_resource type="Resource" id="Resource_glow"]
script = ExtResource("2_em")
emitter_name = "Glow"
warmup = 0.5
spawner = SubResource("Resource_glow_spawner")
spawn_modules = Array[Resource]([SubResource("Resource_glow_shape")])
update_modules = Array[Resource]([SubResource("Resource_glow_svel"), SubResource("Resource_glow_orbit"), SubResource("Resource_glow_dyn"), SubResource("Resource_glow_plane")])
renderer = SubResource("Resource_glow_draw")

[sub_resource type="Resource" id="Resource_shard_spawner"]
script = ExtResource("4_burst")
count = 4

[sub_resource type="BoxMesh" id="BoxMesh_shard"]
size = Vector3(0.1, 0.1, 0.1)

[sub_resource type="Resource" id="Resource_shard_draw"]
script = ExtResource("11_mesh")
mesh = SubResource("BoxMesh_shard")
facing = 1
mesh_rotation_degrees = Vector3(0, 90, 0)
mesh_scale = Vector3(1, 2, 3)
spin_axis = Vector3(0, 2, 0)

[sub_resource type="Resource" id="Resource_shard"]
script = ExtResource("2_em")
emitter_name = "Shard"
spawner = SubResource("Resource_shard_spawner")
renderer = SubResource("Resource_shard_draw")

[sub_resource type="Resource" id="Resource_card_draw"]
script = ExtResource("11_mesh")
mesh = SubResource("BoxMesh_shard")
facing = 2

[sub_resource type="Resource" id="Resource_card"]
script = ExtResource("2_em")
emitter_name = "Card"
spawner = SubResource("Resource_shard_spawner")
renderer = SubResource("Resource_card_draw")

[resource]
script = ExtResource("1_sys")
emitters = Array[ExtResource("2_em")]([SubResource("Resource_glow"), SubResource("Resource_shard"), SubResource("Resource_card")])
"#;

fn parity_project() -> Project {
    let p = Project::new();
    p.write("vfx/parity.tres", PARITY);
    p.bytes("vfx/dot.png", &crate::referenced::png());
    p
}

/// The effect a system resource became.
fn effect_res<'d>(doc: &'d IxDocument, path: &str) -> &'d IxEffect {
    doc.effects
        .iter()
        .find(|e| e.id.as_str() == format!("godot:res://{path}"))
        .unwrap_or_else(|| panic!("no effect {path}: {:?}", doc.effects))
}

/// M21 21.47: what Sparx newly expresses maps from the addon's settings, without the old
/// shortfall reports.
#[test]
fn nova_parity_settings_map_onto_sparx() {
    let doc = parity_project().read();
    let fx = effect_res(&doc, "vfx/parity.tres");
    assert_eq!(fx.name, "parity");
    let glow = emitter(&fx.system, "Glow");
    assert_eq!(glow.warmup, 0.5);
    assert_eq!(
        glow.emission,
        IxEmission::Sphere {
            offset: [0.0; 3],
            radius: 1.0,
            surface: true,
            coverage: Some([0.5, 0.25]),
        }
    );
    let v = glow.velocity_scale.as_ref().unwrap();
    assert_eq!(v.scale, [2.0; 3]);
    assert_eq!(v.curve.first(), Some(&[0.0, 1.0]));
    let o = glow.orbit.as_ref().unwrap();
    assert_eq!((o.radius, o.rate, o.phase), (2.0, 0.5, 0.25));
    assert_eq!((o.x_axis, o.y_axis), ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]));
    let m = glow.material_params.as_ref().unwrap();
    assert_eq!(m.channels[2], [[0.0, 0.25]], "the renderer's default");
    assert_eq!(m.channels[3], [[0.0, 3.0]]);
    assert!(matches!(
        glow.forces.as_slice(),
        [IxParticleForce::Plane { size_reach, .. }] if *size_reach == 0.5
    ));
    assert_eq!(glow.facing_custom, Some([[0.0, 1.0, 0.0], [1.0, 0.0, 0.0]]));
    assert_eq!(glow.pivot, Some([0.5, 1.0]));
    assert_eq!(glow.sort_order, 3);
    let material = glow.material.as_ref().expect("a textured sprite material");
    assert_eq!(material.as_str(), "godot-sprite:res://vfx/dot.png");
    let made = doc
        .materials
        .iter()
        .find(|m| m.id == *material)
        .expect("the material is in the document");
    let pbr = made.model.as_ref().unwrap();
    assert!(pbr.unlit && pbr.base_color_texture.is_some());

    let shard = emitter(&fx.system, "Shard");
    assert!(shard.align_velocity);
    let pose = shard.mesh_pose.as_ref().unwrap();
    assert_eq!(pose.scale, [1.0, 2.0, 3.0]);
    assert!(!pose.face_camera);
    // −Z along the velocity is +Y turned 90° about X; the spin axis turns with it.
    let q = glam::DQuat::from_array(pose.rotation);
    let want = glam::DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2)
        * glam::DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2);
    assert!(
        q.abs_diff_eq(want, 1e-9) || q.abs_diff_eq(-want, 1e-9),
        "{q:?}"
    );
    let axis = glam::DVec3::from_array(pose.spin_axis);
    assert!(axis.abs_diff_eq(glam::DVec3::Z, 1e-9), "{axis:?}");
    let card = emitter(&fx.system, "Card").mesh_pose.as_ref().unwrap();
    assert!(card.face_camera);
    assert_eq!(card.spin_axis, [0.0, 0.0, 1.0]);

    for gone in [
        "warmup",
        "sort_order",
        "texture",
        "facing",
        "pivot",
        "mesh_rotation_degrees",
        "mesh_scale",
        "sphere_coverage",
        "surface_only",
        "radius_scale",
        "write_param_2",
        "script",
    ] {
        let found: Vec<_> = doc
            .report
            .entries
            .iter()
            .filter(|e| e.source_ref.file.ends_with("parity.tres"))
            .filter(|e| e.source_ref.property_path.ends_with(gone))
            .filter(|e| e.severity != Severity::Info)
            .collect();
        assert!(found.is_empty(), "{gone}: {found:#?}");
    }
}

/// M21 21.47 (gap 49): a system resource lowers to an effect asset registered under its
/// path, which a script resolves by that path and which validates and simulates its warmup.
#[test]
fn a_nova_system_resource_is_an_effect_addressed_by_its_path() {
    let p = parity_project();
    let doc = p.read();
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let written = concordia_assets::read_registry(text(
        &plan,
        &format!("{DEST}/{}", concordia_assets::REGISTRY_FILE),
    ))
    .unwrap();
    let entry = written
        .entries
        .iter()
        .find(|e| e.source == "godot:res://vfx/parity.tres" && e.class == "VfxEffect")
        .unwrap_or_else(|| panic!("{:#?}", written.entries));
    assert_eq!(entry.path, format!("{DEST}/effects/parity.vfx.ron"));
    let effect = concordia_sparx::read_effect_with(
        text(&plan, &entry.path),
        &concordia_sparx::NoAssetModules,
    )
    .unwrap_or_else(|d| panic!("{d:#?}"));
    assert_eq!(effect.warmup, Some(0.5));
    let glow = &effect.emitters["Glow"];
    for m in ["spawn_sphere", "keep_velocity"] {
        has_module(&glow.spawn_stack, m);
    }
    for m in [
        "scale_velocity",
        "orbit",
        "dynamic_parameter",
        "collide_plane",
    ] {
        has_module(&glow.update_stack, m);
    }
    let RendererDesc::Sprite {
        facing,
        pivot,
        sort_order,
        ..
    } = &glow.renderers[0]
    else {
        panic!("{:?}", glow.renderers)
    };
    assert_eq!(
        *facing,
        Facing::Custom {
            up: [0.0, 1.0, 0.0],
            normal: [1.0, 0.0, 0.0]
        }
    );
    assert_eq!((*pivot, *sort_order), ([0.5, 1.0], 3));
    let RendererDesc::Mesh { orient, scale, .. } = &effect.emitters["Shard"].renderers[0] else {
        panic!()
    };
    assert_eq!((*orient, *scale), (Orient::Velocity, [1.0, 2.0, 3.0]));
    // M21 21.75: the mesh renderer's default additive blend draws additive meshes.
    assert!(matches!(
        effect.emitters["Card"].renderers[0],
        RendererDesc::Mesh {
            orient: Orient::Camera,
            blend: concordia_sparx::format::Blend::Additive,
            ..
        }
    ));

    let mut sim = ReferenceSim::new(&effect, &ReferenceRun::new(1)).unwrap();
    sim.warm_up().unwrap();
    assert_eq!(
        sim.particles().emitters["Glow"].counters.alive,
        5,
        "half a second of 10/s"
    );

    let out = crate::referenced::materialize(&plan);
    let data = concordia_assets::ScriptData::new(out.path());
    use concordia_script_protocol::query::DataService;
    let got = data.asset_ref("res://vfx/parity.tres").unwrap();
    assert_eq!(path_of(&plan, &got), entry.path);
}

/// M21 21.51: a shot bursting a random count, played twice as fast and raising location events,
/// and a tail spawning at its particles, drawn as a ribbon.
const TRAILS: &str = r#"[gd_resource type="Resource" script_class="NovaSystem" load_steps=12 format=3]

[ext_resource type="Script" path="res://addons/nova/core/nova_system.gd" id="1_sys"]
[ext_resource type="Script" path="res://addons/nova/core/nova_emitter.gd" id="2_em"]
[ext_resource type="Script" path="res://addons/nova/spawners/spawn_burst.gd" id="3_burst"]
[ext_resource type="Script" path="res://addons/nova/spawners/spawn_from_location_events.gd" id="4_events"]
[ext_resource type="Script" path="res://addons/nova/modules/update/generate_location_event.gd" id="5_gen"]
[ext_resource type="Script" path="res://addons/nova/modules/spawn/add_velocity.gd" id="6_vel"]
[ext_resource type="Script" path="res://addons/nova/renderers/ribbon_renderer.gd" id="7_ribbon"]
[ext_resource type="Script" path="res://addons/nova/modules/spawn/initialize_particle.gd" id="8_init"]

[sub_resource type="Resource" id="Resource_shot_spawner"]
script = ExtResource("3_burst")
count = 9
randomize_count = true
count_min = 3

[sub_resource type="Resource" id="Resource_shot_init"]
script = ExtResource("8_init")
lifetime_min = 2.0
lifetime_max = 2.0

[sub_resource type="Resource" id="Resource_shot_vel"]
script = ExtResource("6_vel")

[sub_resource type="Resource" id="Resource_shot_events"]
script = ExtResource("5_gen")

[sub_resource type="Resource" id="Resource_shot"]
script = ExtResource("2_em")
emitter_name = "Shot"
speed_scale = 2.0
spawner = SubResource("Resource_shot_spawner")
spawn_modules = Array[Resource]([SubResource("Resource_shot_init"), SubResource("Resource_shot_vel")])
update_modules = Array[Resource]([SubResource("Resource_shot_events")])

[sub_resource type="Resource" id="Resource_tail_spawner"]
script = ExtResource("4_events")
source_emitter = "Shot"

[sub_resource type="Curve" id="Curve_width"]
_data = [Vector2(0, 1), 0.0, 0.0, 0, 0, Vector2(1, 0), 0.0, 0.0, 0, 0]
point_count = 2

[sub_resource type="Resource" id="Resource_tail_draw"]
script = ExtResource("7_ribbon")
trail_lifetime = 0.25
width_curve = SubResource("Curve_width")
sections = 20
section_segments = 1
blend_mode = 1

[sub_resource type="Resource" id="Resource_tail"]
script = ExtResource("2_em")
emitter_name = "Tail"
spawner = SubResource("Resource_tail_spawner")
renderer = SubResource("Resource_tail_draw")

[resource]
script = ExtResource("1_sys")
emitters = Array[ExtResource("2_em")]([SubResource("Resource_shot"), SubResource("Resource_tail")])
"#;

#[test]
fn nova_trails_random_bursts_and_speed_scale_map_onto_sparx() {
    let p = Project::new();
    p.write("vfx/trails.tres", TRAILS);
    let doc = p.read();
    let fx = effect_res(&doc, "vfx/trails.tres");
    let shot = emitter(&fx.system, "Shot");
    assert_eq!(shot.time_scale, Some(2.0));
    assert_eq!(
        shot.spawn,
        Some(IxSpawn::Burst {
            count: 3,
            every: None,
            most: Some(9)
        })
    );
    let tail = emitter(&fx.system, "Tail");
    assert_eq!(
        tail.spawn,
        Some(IxSpawn::FromEmitter {
            emitter: "Shot".into(),
            count: 1,
            on: IxSpawnEvent::Location
        })
    );
    assert_eq!(
        tail.trail,
        Some(IxTrail {
            segments: 20,
            axis: None
        })
    );
    assert_eq!(
        tail.lifetime, 0.25,
        "trail points live the trail's lifetime"
    );
    assert_eq!(tail.amount, 9 * 16, "room for a point per shot per step");
    for gone in [
        "speed_scale",
        "randomize_count",
        "spawner",
        "script",
        "trail_lifetime",
        "width_curve",
        "sections",
    ] {
        let found: Vec<_> = doc
            .report
            .entries
            .iter()
            .filter(|e| e.source_ref.file.ends_with("trails.tres"))
            .filter(|e| e.source_ref.property_path.ends_with(gone))
            .filter(|e| e.severity != Severity::Info)
            .collect();
        assert!(found.is_empty(), "{gone}: {found:#?}");
    }

    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let path = format!("{DEST}/effects/trails.vfx.ron");
    let effect =
        concordia_sparx::read_effect_with(text(&plan, &path), &concordia_sparx::NoAssetModules)
            .unwrap_or_else(|d| panic!("{d:#?}"));
    let shot = &effect.emitters["Shot"];
    assert_eq!(shot.time_scale, Some(2.0));
    assert!(matches!(
        shot.spawn[..],
        [SpawnRule::Burst {
            count: 3,
            most: Some(9),
            ..
        }]
    ));
    let tail = &effect.emitters["Tail"];
    assert_eq!(
        tail.spawn,
        [SpawnRule::FromParticles {
            emitter: "Shot".into(),
            count: 1,
            on: Default::default()
        }]
    );
    assert_eq!(tail.sim_space, shot.sim_space);
    let RendererDesc::Ribbon { max_segments, .. } = &tail.renderers[0] else {
        panic!("{:?}", tail.renderers)
    };
    assert_eq!(*max_segments, 20);

    // Each shot particle grows its own trail, named by its Id.
    let set = simulate(&effect, &ReferenceRun::new(10)).expect("the effect simulates");
    let shots = set.emitters["Shot"].counters.alive;
    assert!((3..=9).contains(&shots), "{shots}");
    let ribbons: std::collections::BTreeSet<u32> = set.emitters["Tail"]
        .particles
        .iter()
        .map(|p| match p.attributes["ribbon_id"] {
            Value::U32(id) => id,
            ref other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(ribbons.len() as u32, shots);
}

const EVENTS: &str = r#"[gd_resource type="Resource" script_class="NovaSystem" load_steps=12 format=3]

[ext_resource type="Script" path="res://addons/nova/core/nova_system.gd" id="1_sys"]
[ext_resource type="Script" path="res://addons/nova/core/nova_emitter.gd" id="2_em"]
[ext_resource type="Script" path="res://addons/nova/spawners/spawn_rate.gd" id="3_rate"]
[ext_resource type="Script" path="res://addons/nova/modules/update/sub_emitter_event.gd" id="4_event"]
[ext_resource type="Script" path="res://addons/nova/modules/update/follow_emitter.gd" id="5_follow"]
[ext_resource type="Script" path="res://addons/nova/modules/spawn/initialize_particle.gd" id="6_init"]

[sub_resource type="Resource" id="Resource_rate"]
script = ExtResource("3_rate")
rate = 10.0

[sub_resource type="Resource" id="Resource_shell_init"]
script = ExtResource("6_init")
lifetime_min = 1.0
lifetime_max = 1.0

[sub_resource type="Resource" id="Resource_on_death"]
script = ExtResource("4_event")
target_emitter = "Pop"
count = 4
inherit_velocity = 0.5

[sub_resource type="Resource" id="Resource_follow"]
script = ExtResource("5_follow")
strength = 0.5
offset = Vector3(0, 0.5, 0)

[sub_resource type="Resource" id="Resource_shell"]
script = ExtResource("2_em")
emitter_name = "Shell"
spawner = SubResource("Resource_rate")
spawn_modules = Array[Resource]([SubResource("Resource_shell_init")])
update_modules = Array[Resource]([SubResource("Resource_on_death"), SubResource("Resource_follow")])

[sub_resource type="Resource" id="Resource_pop_init"]
script = ExtResource("6_init")
lifetime_min = 0.5
lifetime_max = 0.5

[sub_resource type="Resource" id="Resource_pop"]
script = ExtResource("2_em")
emitter_name = "Pop"
spawner = SubResource("Resource_rate")
spawn_modules = Array[Resource]([SubResource("Resource_pop_init")])

[sub_resource type="Resource" id="Resource_on_spawn"]
script = ExtResource("4_event")
target_emitter = "Pop"
event = 1

[sub_resource type="Resource" id="Resource_continuous"]
script = ExtResource("4_event")
target_emitter = "Glow"
event = 2
rate = 30.0
max_particles = 500

[sub_resource type="Resource" id="Resource_spark"]
script = ExtResource("2_em")
emitter_name = "Spark"
spawner = SubResource("Resource_rate")
update_modules = Array[Resource]([SubResource("Resource_on_spawn"), SubResource("Resource_continuous")])

[sub_resource type="Resource" id="Resource_glow"]
script = ExtResource("2_em")
emitter_name = "Glow"
spawner = SubResource("Resource_rate")

[resource]
script = ExtResource("1_sys")
emitters = Array[ExtResource("2_em")]([SubResource("Resource_shell"), SubResource("Resource_pop"), SubResource("Resource_spark"), SubResource("Resource_glow")])
"#;

/// M21 21.56: the addon's `sub_emitter_event` points its target at the sender's deaths (Sparx
/// death events) or live particles (continuous), its spawn-time event is reported, and
/// `follow_emitter` pulls particles to the emitter (Sparx `follow_emitter`, last of the forces).
#[test]
fn nova_sub_emitter_events_and_follow_emitter_map_onto_sparx() {
    use concordia_sparx::format::SourceEvent;
    let p = Project::new();
    p.write("vfx/events.tres", EVENTS);
    let doc = p.read();
    let fx = effect_res(&doc, "vfx/events.tres");
    let pop = emitter(&fx.system, "Pop");
    assert_eq!(
        pop.spawn,
        Some(IxSpawn::FromEmitter {
            emitter: "Shell".into(),
            count: 4,
            on: IxSpawnEvent::Death
        })
    );
    // The addon's estimate: 11 shells alive (10/s for 1 s, plus one) × 4 × (1 + ⌈0.5 / 1⌉).
    assert_eq!(pop.amount, 88);
    let glow = emitter(&fx.system, "Glow");
    assert_eq!(
        glow.spawn,
        Some(IxSpawn::FromEmitter {
            emitter: "Spark".into(),
            count: 1,
            on: IxSpawnEvent::Location
        })
    );
    assert_eq!(glow.amount, 500, "max_particles sizes the pool");
    let shell = emitter(&fx.system, "Shell");
    assert_eq!(
        shell.follow,
        Some(IxFollow {
            strength: 0.5,
            offset: [0.0, 0.5, 0.0]
        })
    );
    let reported = |gone: &str, severity: Severity| {
        doc.report.entries.iter().any(|e| {
            e.source_ref.file.ends_with("events.tres")
                && e.source_ref.property_path.ends_with(gone)
                && e.severity == severity
        })
    };
    assert!(reported("inherit_velocity", Severity::Approximated));
    assert!(reported("rate", Severity::Approximated));
    assert!(reported("event", Severity::Dropped), "spawn events");
    assert!(!reported("script", Severity::Dropped), "both modules map");

    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let path = format!("{DEST}/effects/events.vfx.ron");
    let effect =
        concordia_sparx::read_effect_with(text(&plan, &path), &concordia_sparx::NoAssetModules)
            .unwrap_or_else(|d| panic!("{d:#?}"));
    let pop = &effect.emitters["Pop"];
    assert_eq!(pop.source(), Some("Shell"));
    assert_eq!(pop.source_event(), SourceEvent::Death);
    assert_eq!(
        effect.emitters["Glow"].source_event(),
        SourceEvent::Location
    );
    let shell = &effect.emitters["Shell"];
    let follow = shell
        .update_stack
        .iter()
        .position(|m| m.module == "builtin:vfx-module/follow_emitter")
        .expect("follow_emitter");
    let gravity = shell
        .update_stack
        .iter()
        .position(|m| m.module == "builtin:vfx-module/gravity")
        .unwrap();
    assert!(follow > gravity, "it overrides the forces");
    let follows = match shell.sim_space {
        SimSpace::World => 1,
        SimSpace::Local => 0,
    };
    assert_eq!(
        shell.update_stack[follow].args["follow"],
        concordia_sparx::format::ParamValue::Lit(Value::U32(follows))
    );
}

/// M21 21.73 (review item 2): a system resource reached only by path (`preload`) brings its
/// renderers' sub-resource materials into the document, as a scene's system does.
#[test]
fn a_preloaded_system_resource_brings_its_materials() {
    let p = Project::new();
    p.write("vfx/burst.tres", SYSTEM);
    let doc = p.read();
    let id = "godot:res://vfx/burst.tres::StandardMaterial3D_glow";
    let effect = effect_res(&doc, "vfx/burst.tres");
    assert!(
        effect
            .system
            .emitters
            .iter()
            .any(|e| e.material.as_ref().is_some_and(|m| m.as_str() == id)),
        "{:?}",
        effect.system.emitters
    );
    assert!(
        doc.materials.iter().any(|m| m.id.as_str() == id),
        "{:?}",
        doc.materials
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>()
    );
}

/// M21 21.76: a system saved as its own file is reported once, on that file: the node playing
/// it adds no entries of its own about the emitters, and plays the resource's effect.
#[test]
fn a_shared_system_is_reported_once_on_its_resource() {
    // Something to report: since 21.94 the system maps with no entries of its own.
    let p = Project::new();
    p.write("scenes/burst.tscn", SCENE);
    let trail = "emitter_name = \"Trail\"";
    assert_eq!(SYSTEM.matches(trail).count(), 1);
    p.write(
        "vfx/burst.tres",
        &SYSTEM.replace(trail, &format!("{trail}\nspeed_scale = 0.0")),
    );
    let doc = p.read();
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let on = |entries: &[ReportEntry], file: &str| -> usize {
        entries
            .iter()
            .filter(|e| e.category == ReportCategory::Effects)
            .filter(|e| e.source_ref.file.contains(file) || e.source_ref.object.contains(file))
            .count()
    };
    assert!(
        on(&plan.report.entries, "vfx/burst.tres") > 0,
        "the resource's entries"
    );
    assert_eq!(on(&doc.report.entries, "scenes/burst.tscn"), 0);
    assert_eq!(on(&plan.report.entries, "scenes/burst.tscn"), 0);
    let s = read_scene(&plan, "burst");
    let vfx: concordia_sparx::engine::VfxEffect = get(entity(&s, "Burst"), "VfxEffect");
    assert_eq!(
        path_of(&plan, &vfx.effect),
        format!("{DEST}/effects/burst.vfx.ron")
    );
}
