//! M21 21.22: a Niagara-style GDScript particle addon's system node maps by its resources (a
//! system of emitters, each a spawner, module stacks and a renderer) onto a Sparx effect with
//! one emitter each, instead of becoming a script to translate. The fixtures are hand-written
//! from the addon's resource schema; the addon's scripts need not be present.

use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;
use concordia_sparx::format::{Blend, Facing, RendererDesc, SimSpace, SpawnRule, Value};
use concordia_sparx::reference::{ReferenceRun, simulate};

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

/// The node is not a script to translate: its system's emitters map, the trail is reported.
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
    assert_eq!(names, ["Sparks", "Smoke", "Debris"]);
    let entries = &doc.report.entries;
    assert!(
        !entries
            .iter()
            .any(|e| e.severity == Severity::NeedsAgent && e.source_ref.object == "Burst"),
        "nothing about the node needs an agent"
    );
    assert_reported(entries, "Burst", "nova_emitter.spawner", Severity::Dropped);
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
            every: None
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
            every: Some(1.0)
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
            height: 1.0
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
                size_reach: 0.0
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
    assert_eq!(names, ["Debris", "Smoke", "Sparks"]);

    let sparks = &effect.emitters["Sparks"];
    assert_eq!(
        sparks.spawn,
        [SpawnRule::Burst {
            at: 0.0,
            count: 12,
            every: None
        }]
    );
    for m in ["init_color", "init_size", "init_frame", "init_rotation"] {
        has_module(&sparks.spawn_stack, m);
    }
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
            every: Some(1.0)
        }],
        "the burst repeats each period (M21 21.47)"
    );
    assert_eq!(
        debris.sim_space,
        SimSpace::Local,
        "placed forces simulate locally"
    );
    has_module(&debris.spawn_stack, "init_velocity_from_point");
    for m in ["point_attractor", "collide_plane"] {
        has_module(&debris.update_stack, m);
    }
    assert!(matches!(debris.renderers[0], RendererDesc::Mesh { .. }));
    assert_reported(
        &plan.report.entries,
        "Burst",
        "local_coords",
        Severity::Approximated,
    );

    // A third of a second in: the sparks burst, the smoke waits for its delay, the first debris.
    let set = simulate(&effect, &ReferenceRun::new(20)).expect("the effect simulates");
    let alive = |name: &str| set.emitters[name].counters.alive;
    assert_eq!(alive("Sparks"), 12);
    assert_eq!(alive("Smoke"), 0);
    assert_eq!(alive("Debris"), 1);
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
