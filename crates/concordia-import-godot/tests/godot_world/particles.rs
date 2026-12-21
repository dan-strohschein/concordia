//! Particles (M11 V11): `GPUParticles3D` with a `ParticleProcessMaterial`, and
//! `CPUParticles3D`, become `.vfx.ron` effects built from Sparx's built-in modules; parameters
//! no module expresses are reported.

use std::collections::BTreeMap;

use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;
use concordia_sparx::format::{ModuleUse, ParamValue, RendererDesc, SimSpace, SpawnRule, Value};

use crate::engine::*;
use crate::support::*;

const SPARKLES: &str = r#"[gd_scene format=3]

[sub_resource type="Gradient" id="Gradient_fade"]
offsets = PackedFloat32Array(0, 1)
colors = PackedColorArray(1, 1, 1, 1, 0.5, 0.5, 0.5, 0)

[sub_resource type="GradientTexture1D" id="GradientTexture1D_fade"]
gradient = SubResource("Gradient_fade")

[sub_resource type="ParticleProcessMaterial" id="ParticleProcessMaterial_sparkles"]
emission_shape = 1
emission_sphere_radius = 0.3
direction = Vector3(0, 1, 0)
spread = 30.0
initial_velocity_min = 0.5
initial_velocity_max = 1.0
gravity = Vector3(0, -1, 0)
damping_min = 0.2
damping_max = 0.2
scale_min = 0.5
scale_max = 1.0
color = Color(1, 0.85, 0.5, 1)
color_ramp = SubResource("GradientTexture1D_fade")

[sub_resource type="StandardMaterial3D" id="StandardMaterial3D_spark"]
shading_mode = 0
albedo_color = Color(1, 0.9, 0.6, 1)

[sub_resource type="QuadMesh" id="QuadMesh_spark"]
material = SubResource("StandardMaterial3D_spark")
size = Vector2(0.15, 0.15)

[sub_resource type="ParticleProcessMaterial" id="ParticleProcessMaterial_odd"]
emission_shape = 4
orbit_velocity_min = 2.0
angular_velocity_min = 90.0
angular_velocity_max = 90.0
hue_variation_min = -0.1
collision_mode = 1
sub_emitter_mode = 1

[node name="Fx" type="Node3D"]

[node name="Sparkles" type="GPUParticles3D" parent="."]
amount = 16
lifetime = 1.2
fixed_fps = 30
visibility_aabb = AABB(-1, -1, -1, 2, 2.5, 2)
process_material = SubResource("ParticleProcessMaterial_sparkles")
draw_pass_1 = SubResource("QuadMesh_spark")

[node name="Burst" type="GPUParticles3D" parent="."]
amount = 10
one_shot = true
explosiveness = 1.0
local_coords = true
process_material = SubResource("ParticleProcessMaterial_sparkles")
draw_pass_1 = SubResource("QuadMesh_spark")

[node name="Smoke" type="CPUParticles3D" parent="."]
amount = 6
lifetime = 2.0
emission_shape = 3
emission_box_extents = Vector3(1, 0.5, 1)
direction = Vector3(0, 1, 0)
spread = 10.0
initial_velocity_min = 0.2
initial_velocity_max = 0.4
gravity = Vector3(0, 0.5, 0)

[node name="Odd" type="GPUParticles3D" parent="."]
trail_enabled = true
process_material = SubResource("ParticleProcessMaterial_odd")
"#;

fn fx_project() -> Project {
    let p = Project::new();
    p.write("scenes/fx.tscn", SPARKLES);
    p
}

fn args(m: &ModuleUse) -> &BTreeMap<String, ParamValue> {
    &m.args
}

fn module<'e>(stack: &'e [ModuleUse], name: &str) -> &'e ModuleUse {
    let reference = format!("builtin:vfx-module/{name}");
    stack
        .iter()
        .find(|m| m.module == reference)
        .unwrap_or_else(|| {
            let names: Vec<&str> = stack.iter().map(|m| m.module.as_str()).collect();
            panic!("no {name}: {names:?}")
        })
}

fn lit(m: &ModuleUse, arg: &str) -> Value {
    match args(m).get(arg) {
        Some(ParamValue::Lit(v)) => *v,
        other => panic!("{}.{arg}: {other:?}", m.module),
    }
}

#[test]
fn gpu_particles_map_to_vfx_effect() {
    let p = fx_project();
    let doc = p.read();
    let fx = scene(&doc, "scenes/fx.tscn");
    let IxComponent::Particles(sparkles) = component(node(fx, "Sparkles"), "Particles") else {
        unreachable!()
    };
    assert_eq!((sparkles.amount, sparkles.lifetime), (16, 1.2));
    assert_eq!(
        sparkles.emission,
        IxEmission::Sphere {
            offset: [0.0; 3],
            radius: 0.3,
            surface: false,
            coverage: None
        }
    );
    assert_eq!(sparkles.bounds, Some([-1.0, -1.0, -1.0, 1.0, 1.5, 1.0]));
    assert_eq!(sparkles.size, [0.15, 0.15]);
    assert_eq!(sparkles.color_ramp.len(), 2);
    let spark = IxId::new("godot:res://scenes/fx.tscn::StandardMaterial3D_spark");
    assert_eq!(
        sparkles.material.as_ref(),
        Some(&spark),
        "the draw pass's material"
    );
    assert!(
        doc.materials.iter().any(|m| m.id == spark),
        "the sprite material is in the document"
    );
    let srgb_half = ((0.5f64 + 0.055) / 1.055).powf(2.4);
    let last = sparkles.color_ramp[1].color;
    assert!(
        (last[0] - srgb_half).abs() < 1e-6 && last[3] == 0.0,
        "ramp stops are stored linear: {last:?}"
    );

    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let s = read_scene(&plan, "fx");

    let (vfx, effect) = effect_of(&plan, &s, "Sparkles");
    assert!(vfx.playing);
    let e = effect.emitters.values().next().unwrap();
    let RendererDesc::Sprite { material, .. } = &e.renderers[0] else {
        panic!("{:?}", e.renderers)
    };
    let spark_asset = plan
        .files
        .iter()
        .find(|f| f.path.ends_with(".material.ron"))
        .and_then(|f| f.asset.as_ref())
        .map(|a| a.id)
        .expect("the material is lowered");
    assert_eq!(material, &format!("asset:{spark_asset}"), "sprites use it");
    assert_eq!(effect.emitters.len(), 1);
    assert_eq!(e.capacity, 16);
    assert_eq!(
        e.sim_space,
        SimSpace::World,
        "Godot's local_coords is off by default"
    );
    assert_eq!(e.bounds.min, [-1.0, -1.0, -1.0]);
    assert_eq!(e.bounds.max, [1.0, 1.5, 1.0]);
    let [
        SpawnRule::Rate {
            per_second: ParamValue::Lit(Value::F32(rate)),
            jitter: 0.0,
        },
    ] = e.spawn.as_slice()
    else {
        panic!("{:?}", e.spawn)
    };
    assert!(
        (rate - 16.0 / 1.2).abs() < 1e-4,
        "amount per lifetime: {rate}"
    );
    let sphere = module(&e.spawn_stack, "spawn_sphere");
    assert_eq!(lit(sphere, "radius"), Value::F32(0.3));
    let life = module(&e.spawn_stack, "init_lifetime");
    assert_eq!(lit(life, "shortest"), Value::F32(1.2));
    assert_eq!(lit(life, "longest"), Value::F32(1.2));
    let cone = module(&e.spawn_stack, "init_velocity_cone");
    assert_eq!(lit(cone, "direction"), Value::Float3([0.0, 1.0, 0.0]));
    assert_eq!(lit(cone, "angle"), Value::F32(30f32.to_radians()));
    assert_eq!(lit(cone, "slowest"), Value::F32(0.5));
    assert_eq!(lit(cone, "fastest"), Value::F32(1.0));
    let gravity = module(&e.update_stack, "gravity");
    assert_eq!(
        lit(gravity, "acceleration"),
        Value::Float3([0.0, -1.0, 0.0])
    );
    module(&e.update_stack, "drag");
    let color = module(&e.update_stack, "color_over_life");
    let Value::Float4(start) = lit(color, "start") else {
        panic!()
    };
    let Value::Float4(end) = lit(color, "end") else {
        panic!()
    };
    assert_eq!(start[3], 1.0);
    assert_eq!(end[3], 0.0, "the ramp fades out");
    assert!(
        start[1] < 0.85,
        "Godot colours are sRGB; Sparx's are linear: {start:?}"
    );
    let size = module(&e.update_stack, "size_over_life");
    let Value::Float2(size) = lit(size, "start") else {
        panic!()
    };
    assert!((size[0] - 0.15 * 0.75).abs() < 1e-6, "{size:?}");
    assert_eq!(e.renderers.len(), 1);

    // A one-shot, fully explosive emitter is one burst, simulated in the node's space.
    let (_, burst) = effect_of(&plan, &s, "Burst");
    let e = burst.emitters.values().next().unwrap();
    assert_eq!(
        e.spawn,
        [SpawnRule::Burst {
            at: 0.0,
            count: 10,
            every: None,
            most: None
        }]
    );
    assert_eq!(e.sim_space, SimSpace::Local);

    // CPUParticles3D carries the same parameters on the node.
    let (_, smoke) = effect_of(&plan, &s, "Smoke");
    let e = smoke.emitters.values().next().unwrap();
    assert_eq!(e.capacity, 6);
    let spawn = module(&e.spawn_stack, "spawn_box");
    assert_eq!(lit(spawn, "extent"), Value::Float3([1.0, 0.5, 1.0]));
    let gravity = module(&e.update_stack, "gravity");
    assert_eq!(lit(gravity, "acceleration"), Value::Float3([0.0, 0.5, 0.0]));
}

#[test]
fn unmapped_particle_params_reported() {
    let p = fx_project();
    let doc = p.read();
    let entries = &doc.report.entries;
    for param in [
        "process_material/orbit_velocity_min",
        "process_material/angular_velocity_min",
        "process_material/hue_variation_min",
        "process_material/sub_emitter_mode",
    ] {
        assert_reported(entries, "Odd", param, Severity::Dropped);
    }
    // M21 21.53: collision maps to scene-depth collision.
    assert_reported(
        entries,
        "Odd",
        "process_material/collision_mode",
        Severity::Approximated,
    );
    assert_reported(
        entries,
        "Odd",
        "process_material/emission_shape",
        Severity::Approximated,
    );
    let fx = scene(&doc, "scenes/fx.tscn");
    let IxComponent::Unknown { raw, .. } = node(fx, "Odd")
        .components
        .iter()
        .find(|c| matches!(c, IxComponent::Unknown { source_type, .. } if source_type == "ParticleProcessMaterial:properties"))
        .expect("the material's unmapped values are kept")
    else {
        unreachable!()
    };
    assert_eq!(raw["orbit_velocity_min"], 2.0);
    // Node properties no module expresses go to provenance like any leftover.
    let IxComponent::Unknown { raw, .. } = node(fx, "Odd")
        .components
        .iter()
        .find(|c| matches!(c, IxComponent::Unknown { source_type, .. } if source_type == "GPUParticles3D:properties"))
        .expect("trail_enabled is kept")
    else {
        unreachable!()
    };
    assert_eq!(raw["trail_enabled"], true);
    // fixed_fps is not a module parameter: Sparx steps with the engine.
    assert_reported(entries, "Sparkles", "fixed_fps", Severity::Approximated);
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let record = plan
        .provenance
        .records
        .iter()
        .find(|r| r.source == "godot:res://scenes/fx.tscn/Odd")
        .unwrap();
    assert!(
        record
            .unmapped
            .iter()
            .any(|u| u.feature == "Unknown:ParticleProcessMaterial:properties"),
        "{record:#?}"
    );
}

const SPRITES: &str = r#"[gd_scene format=3]

[ext_resource type="Material" path="res://materials/missing.tres" id="1_lost"]

[sub_resource type="StandardMaterial3D" id="StandardMaterial3D_ok"]
albedo_color = Color(1, 0, 0, 1)

[sub_resource type="QuadMesh" id="QuadMesh_ok"]
material = SubResource("StandardMaterial3D_ok")

[sub_resource type="QuadMesh" id="QuadMesh_lost"]
material = ExtResource("1_lost")

[sub_resource type="QuadMesh" id="QuadMesh_bare"]

[node name="Fx" type="Node3D"]

[node name="Good" type="CPUParticles3D" parent="."]
mesh = SubResource("QuadMesh_ok")

[node name="Lost" type="CPUParticles3D" parent="."]
mesh = SubResource("QuadMesh_lost")

[node name="Bare" type="CPUParticles3D" parent="."]
mesh = SubResource("QuadMesh_bare")
"#;

#[test]
fn particle_sprite_materials_resolve_or_are_reported() {
    let p = Project::new();
    p.write("scenes/sprites.tscn", SPRITES);
    let doc = p.read();
    let entries = &doc.report.entries;
    assert_reported(entries, "Lost", "draw_material", Severity::Approximated);
    assert!(
        !reported(entries, "Good", "draw_material", Severity::Approximated),
        "a material that resolves is not reported"
    );

    let plan = p.lower(&doc);
    let lowered = &plan.report.entries;
    assert_reported(lowered, "Bare", "sprite_material", Severity::Approximated);
    assert!(
        !reported(lowered, "Good", "sprite_material", Severity::Approximated),
        "a lowered material is used, not reported"
    );
    let s = read_scene(&plan, "sprites");
    let (_, effect) = effect_of(&plan, &s, "Bare");
    let RendererDesc::Sprite { material, .. } = &effect.emitters["main"].renderers[0] else {
        panic!()
    };
    assert_eq!(material, "builtin:material/default");
}

const RINGS: &str = r#"[gd_scene format=3]

[sub_resource type="Curve" id="Curve_grow"]
_data = [Vector2(0, 0.5), 0.0, 1.0, 0, 0, Vector2(1, 1.5), 1.0, 0.0, 0, 0]
point_count = 2

[sub_resource type="CurveTexture" id="CurveTexture_grow"]
curve = SubResource("Curve_grow")

[sub_resource type="Curve" id="Curve_fade"]
_data = [Vector2(0, 1), 0.0, 0.0, 0, 0, Vector2(0.5, 1), 0.0, 0.0, 0, 0, Vector2(1, 0), 0.0, 0.0, 0, 0]
point_count = 3

[sub_resource type="CurveTexture" id="CurveTexture_fade"]
curve = SubResource("Curve_fade")

[sub_resource type="Gradient" id="Gradient_three"]
offsets = PackedFloat32Array(0, 0.25, 1)
colors = PackedColorArray(1, 0, 0, 1, 0, 1, 0, 1, 0, 0, 1, 1)

[sub_resource type="ParticleProcessMaterial" id="ParticleProcessMaterial_ring"]
emission_shape = 6
emission_shape_offset = Vector3(0, 1, 0)
emission_shape_scale = Vector3(2, 2, 2)
emission_ring_axis = Vector3(0, 1, 0)
emission_ring_radius = 1.5
emission_ring_inner_radius = 0.5
emission_ring_height = 0.2
scale_curve = SubResource("CurveTexture_grow")
alpha_curve = SubResource("CurveTexture_fade")
color_ramp = SubResource("Gradient_three")
particle_flag_align_y = true
angle_min = -45.0
angle_max = 90.0
turbulence_enabled = true
turbulence_noise_strength = 2.0
turbulence_noise_scale = 4.0
turbulence_noise_speed = Vector3(0, 0.5, 0)

[sub_resource type="StandardMaterial3D" id="StandardMaterial3D_draw"]
albedo_color = Color(1, 0, 0, 1)

[sub_resource type="StandardMaterial3D" id="StandardMaterial3D_over"]
albedo_color = Color(0, 0, 1, 1)

[sub_resource type="QuadMesh" id="QuadMesh_ring"]
material = SubResource("StandardMaterial3D_draw")
size = Vector2(0.2, 0.4)

[sub_resource type="Curve" id="Curve_cpu"]
_data = [Vector2(0, 1), 0.0, 0.0, 0, 0, Vector2(1, 0), 0.0, 0.0, 0, 0]
point_count = 2

[node name="Fx" type="Node3D"]

[node name="Ring" type="GPUParticles3D" parent="."]
amount = 32
cast_shadow = 0
randomness = 0.5
material_override = SubResource("StandardMaterial3D_over")
process_material = SubResource("ParticleProcessMaterial_ring")
draw_pass_1 = SubResource("QuadMesh_ring")

[node name="Plain" type="GPUParticles3D" parent="."]
process_material = SubResource("ParticleProcessMaterial_ring")
draw_pass_1 = SubResource("QuadMesh_ring")

[node name="Shrink" type="CPUParticles3D" parent="."]
emission_shape = 6
scale_amount_curve = SubResource("Curve_cpu")
"#;

fn curve_arg<'m>(m: &'m ModuleUse, arg: &str) -> &'m str {
    match args(m).get(arg) {
        Some(ParamValue::Curve(c)) => c,
        other => panic!("{}.{arg}: {other:?}", m.module),
    }
}

#[test]
fn ring_emission_curves_and_render_flags_map() {
    let p = Project::new();
    p.write("scenes/rings.tscn", RINGS);
    let doc = p.read();
    let fx = scene(&doc, "scenes/rings.tscn");
    let IxComponent::Particles(ring) = component(node(fx, "Ring"), "Particles") else {
        unreachable!()
    };
    // The shape scale is the emitter's, per axis about the shape's centre (M21 21.94).
    assert_eq!(
        ring.emission,
        IxEmission::Ring {
            offset: [0.0, 1.0, 0.0],
            axis: [0.0, 1.0, 0.0],
            radius: 1.5,
            inner_radius: 0.5,
            height: 0.2,
            arc: None,
        }
    );
    assert_eq!(ring.emission_scale, Some([2.0; 3]));
    assert_eq!(ring.randomness, 0.5, "the emission-time randomness");
    // The scale curve is the Hermite through its points: 0.5 → 1.5 with slope 1 at both ends
    // and 0 between, sampled; its ends are exact.
    let first = ring.scale_curve.first().unwrap();
    let last = ring.scale_curve.last().unwrap();
    assert_eq!((first[0], first[1]), (0.0, 0.5));
    assert_eq!((last[0], last[1]), (1.0, 1.5));
    assert!(ring.scale_curve.len() > 2, "sampled between the points");
    // The ramp's three stops times the alpha curve, keyed at both.
    let at = |t: f64| ring.color_ramp.iter().find(|s| (s.offset - t).abs() < 1e-9);
    assert_eq!(at(0.25).unwrap().color[1], 1.0, "the green stop is kept");
    assert_eq!(
        at(0.5).unwrap().color[3],
        1.0,
        "the alpha curve's middle key"
    );
    assert_eq!(
        at(1.0).unwrap().color[3],
        0.0,
        "faded out by the alpha curve"
    );
    assert!(
        at(1.0).unwrap().color[2] > 0.99,
        "the ramp's last stop is blue"
    );
    let over = IxId::new("godot:res://scenes/rings.tscn::StandardMaterial3D_over");
    assert_eq!(
        ring.material.as_ref(),
        Some(&over),
        "material_override wins"
    );
    assert!(!ring.cast_shadows, "cast_shadow = 0");
    assert!(ring.align_velocity);
    assert_eq!(ring.angle_deg, [-45.0, 90.0]);
    let t = ring.turbulence.as_ref().expect("turbulence");
    assert_eq!((t.strength, t.scale, t.speed), (2.0, 4.0, [0.0, 0.5, 0.0]));
    assert_eq!(t.influence, [0.1, 0.1], "Godot's default influence range");
    assert!(t.steer, "Godot's turbulence steers, starting no motion");
    let IxComponent::Particles(plain) = component(node(fx, "Plain"), "Particles") else {
        unreachable!()
    };
    assert!(plain.cast_shadows, "Godot casts shadows by default");
    let draw = IxId::new("godot:res://scenes/rings.tscn::StandardMaterial3D_draw");
    assert_eq!(plain.material.as_ref(), Some(&draw));
    let IxComponent::Particles(shrink) = component(node(fx, "Shrink"), "Particles") else {
        unreachable!()
    };
    assert_eq!(
        shrink.scale_curve.last().map(|k| k[1]),
        Some(0.0),
        "CPU particles' scale_amount_curve"
    );
    assert!(matches!(shrink.emission, IxEmission::Ring { radius, .. } if radius == 1.0));

    let entries = &doc.report.entries;
    assert!(!reported(
        entries,
        "Ring",
        "randomness",
        Severity::Approximated
    ));
    assert_reported(
        entries,
        "Ring",
        "process_material/turbulence_enabled",
        Severity::Info,
    );
    for mapped in [
        "process_material/scale_curve",
        "process_material/alpha_curve",
        "process_material/emission_ring_radius",
        "process_material/particle_flag_align_y",
        "material_override",
        "cast_shadow",
    ] {
        assert!(
            !reported(entries, "Ring", mapped, Severity::Dropped),
            "{mapped} maps"
        );
    }

    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let s = read_scene(&plan, "rings");
    let (_, effect) = effect_of(&plan, &s, "Ring");
    let e = &effect.emitters["main"];
    let spawn = module(&e.spawn_stack, "spawn_ring");
    assert_eq!(lit(spawn, "radius"), Value::F32(1.5));
    assert_eq!(lit(spawn, "inner_radius"), Value::F32(0.5));
    assert_eq!(lit(spawn, "scale"), Value::Float3([2.0; 3]));
    assert!(
        matches!(e.spawn[0], SpawnRule::Rate { jitter, .. } if jitter == 0.5),
        "{:?}",
        e.spawn
    );
    assert_eq!(lit(spawn, "axis"), Value::Float3([0.0, 1.0, 0.0]));
    let rotation = module(&e.spawn_stack, "init_rotation");
    assert_eq!(lit(rotation, "smallest"), Value::F32((-45f32).to_radians()));
    let noise = module(&e.update_stack, "curl_noise_force");
    assert_eq!(lit(noise, "frequency"), Value::F32(0.25));
    assert_eq!(lit(noise, "scroll"), Value::Float3([0.0, 0.125, 0.0]));
    assert_eq!(
        lit(noise, "strength"),
        Value::F32(0.2),
        "strength × influence"
    );
    assert_eq!(lit(noise, "by_speed"), Value::U32(1));
    let color = module(&e.update_stack, "color_over_life");
    assert_eq!(curve_arg(color, "start"), curve_arg(color, "end"));
    assert!(curve_arg(color, "start").starts_with("0.0: (1.0, 0.0, 0.0, 1.0)"));
    let size = module(&e.update_stack, "size_over_life");
    let curve = concordia_sparx::interface::parse_curve(curve_arg(size, "start")).unwrap();
    assert_eq!(curve.width, 2);
    let start = curve.eval(0.0);
    assert!((start[0] - 0.2 * 0.5).abs() < 1e-6 && (start[1] - 0.4 * 0.5).abs() < 1e-6);
    let end = curve.eval(1.0);
    assert!((end[0] - 0.2 * 1.5).abs() < 1e-6, "{end:?}");
    let RendererDesc::Sprite {
        facing,
        cast_shadows,
        ..
    } = &e.renderers[0]
    else {
        panic!()
    };
    assert_eq!(*facing, concordia_sparx::format::Facing::Velocity);
    assert!(!cast_shadows);
}

const SHAPED: &str = r#"[gd_scene format=3]

[sub_resource type="Curve" id="Curve_ease"]
_data = [Vector2(0, 1), 0.0, 0.0, 0, 0, Vector2(1, 0), 0.0, 0.0, 0, 0]
point_count = 2

[sub_resource type="CurveTexture" id="CurveTexture_ease"]
curve = SubResource("Curve_ease")

[sub_resource type="Curve" id="Curve_limit"]
max_value = 10.0
_data = [Vector2(0, 8), 0.0, 0.0, 0, 0, Vector2(1, 2), 0.0, 0.0, 0, 0]
point_count = 2

[sub_resource type="CurveTexture" id="CurveTexture_limit"]
curve = SubResource("Curve_limit")

[sub_resource type="ParticleProcessMaterial" id="ParticleProcessMaterial_shaped"]
initial_velocity_min = 4.0
initial_velocity_max = 6.0
radial_velocity_min = 1.0
radial_velocity_max = 2.0
radial_velocity_curve = SubResource("CurveTexture_ease")
velocity_pivot = Vector3(0, 0.5, 0)
velocity_limit_curve = SubResource("CurveTexture_limit")

[sub_resource type="ParticleProcessMaterial" id="ParticleProcessMaterial_steady"]
radial_velocity_min = -1.5
radial_velocity_max = -1.5

[sub_resource type="StandardMaterial3D" id="StandardMaterial3D_glow"]
transparency = 1
blend_mode = 1
shading_mode = 0

[sub_resource type="StandardMaterial3D" id="StandardMaterial3D_leaf"]
transparency = 2
alpha_scissor_threshold = 0.4

[sub_resource type="QuadMesh" id="QuadMesh_leaf"]
material = SubResource("StandardMaterial3D_leaf")

[node name="Fx" type="Node3D"]

[node name="Shaped" type="GPUParticles3D" parent="."]
amount = 20
lifetime = 2.0
one_shot = true
explosiveness = 0.5
material_override = SubResource("StandardMaterial3D_glow")
process_material = SubResource("ParticleProcessMaterial_shaped")

[node name="Steady" type="GPUParticles3D" parent="."]
local_coords = true
explosiveness = 0.5
process_material = SubResource("ParticleProcessMaterial_steady")
draw_pass_1 = SubResource("QuadMesh_leaf")
"#;

/// M21 21.22: radial velocity (range, curve and pivot), the velocity limit curve, a one-shot's
/// explosiveness, and the sprite's blend and shading from its material.
#[test]
fn radial_velocity_speed_limits_explosiveness_and_sprite_look_map() {
    let p = Project::new();
    p.write("scenes/shaped.tscn", SHAPED);
    let doc = p.read();
    let fx = scene(&doc, "scenes/shaped.tscn");
    let IxComponent::Particles(shaped) = component(node(fx, "Shaped"), "Particles") else {
        unreachable!()
    };
    assert_eq!(shaped.radial_speed, [1.0, 2.0]);
    assert_eq!(shaped.velocity_pivot, [0.0, 0.5, 0.0]);
    assert_eq!(shaped.radial_curve.first(), Some(&[0.0, 1.0]));
    assert_eq!(shaped.radial_curve.last(), Some(&[1.0, 0.0]));
    assert_eq!(shaped.speed_limit.first(), Some(&[0.0, 8.0]));
    assert_eq!(shaped.speed_limit.last(), Some(&[1.0, 2.0]));
    let entries = &doc.report.entries;
    for mapped in [
        "process_material/radial_velocity_min",
        "process_material/radial_velocity_max",
        "process_material/radial_velocity_curve",
        "process_material/velocity_pivot",
        "process_material/velocity_limit_curve",
    ] {
        assert!(
            !reported(entries, "Shaped", mapped, Severity::Dropped),
            "{mapped} maps"
        );
    }

    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let lowered = &plan.report.entries;
    let s = read_scene(&plan, "shaped");
    let (_, effect) = effect_of(&plan, &s, "Shaped");
    let e = &effect.emitters["main"];
    // One cycle's particles spawn evenly over its first half, exactly; nothing to report.
    let [
        SpawnRule::Rate {
            per_second: ParamValue::Lit(Value::F32(rate)),
            jitter: 0.0,
        },
    ] = e.spawn.as_slice()
    else {
        panic!("{:?}", e.spawn)
    };
    assert!((rate - 20.0).abs() < 1e-4, "20 particles over 1 s: {rate}");
    assert_eq!(e.duration, Some(1.0));
    assert!(!reported(
        lowered,
        "Shaped",
        "explosiveness",
        Severity::Approximated
    ));
    // The radial speed is drawn per particle, shaped by the curve, from a pivot that moves
    // with the emitter (World particles).
    let radial = module(&e.update_stack, "radial_velocity");
    assert_eq!(
        args(radial)["speed"],
        ParamValue::Random {
            min: Value::F32(1.0),
            max: Value::F32(2.0)
        }
    );
    assert_eq!(lit(radial, "follow"), Value::U32(1));
    assert_eq!(lit(radial, "pivot"), Value::Float3([0.0, 0.5, 0.0]));
    let ease = concordia_sparx::interface::parse_curve(curve_arg(radial, "scale")).unwrap();
    assert!((ease.eval(0.0)[0] - 1.0).abs() < 1e-6 && ease.eval(1.0)[0].abs() < 1e-6);
    let limit = module(&e.update_stack, "limit_speed");
    let limit = concordia_sparx::interface::parse_curve(curve_arg(limit, "limit")).unwrap();
    assert!((limit.eval(0.0)[0] - 8.0).abs() < 1e-5);
    assert!((limit.eval(1.0)[0] - 2.0).abs() < 1e-5);
    // An additive, unshaded material draws additive, unlit sprites; alpha transparency
    // disables Godot's shadow casting, so they cast none, unreported (M21 21.94).
    let RendererDesc::Sprite {
        blend,
        lighting,
        cast_shadows,
        ..
    } = &e.renderers[0]
    else {
        panic!()
    };
    assert_eq!(*blend, concordia_sparx::format::Blend::Additive);
    assert_eq!(*lighting, concordia_sparx::format::Lighting::Unlit);
    assert!(!cast_shadows);

    // A constant inward speed in a local emitter: a literal, the pivot in the node's space; a
    // looping emitter's explosiveness repeats its cycle's bursts (M21 21.75); an alpha-scissor,
    // shaded material clips and is lit.
    let (_, steady) = effect_of(&plan, &s, "Steady");
    let e = &steady.emitters["main"];
    let radial = module(&e.update_stack, "radial_velocity");
    assert_eq!(lit(radial, "speed"), Value::F32(-1.5));
    assert_eq!(lit(radial, "follow"), Value::U32(0));
    assert_eq!(lit(radial, "scale"), Value::F32(1.0));
    assert!(
        !e.update_stack
            .iter()
            .any(|m| m.module.ends_with("/limit_speed")),
        "no limit without a curve"
    );
    // 8 particles over the first half of each 1 s cycle: one burst each, every cycle.
    assert_eq!(e.spawn.len(), 8, "{:?}", e.spawn);
    assert_eq!(
        e.spawn[1],
        SpawnRule::Burst {
            at: 0.0625,
            count: 1,
            every: Some(1.0),
            most: None
        }
    );
    assert!(!reported(
        lowered,
        "Steady",
        "explosiveness",
        Severity::Approximated
    ));
    let RendererDesc::Sprite {
        blend, lighting, ..
    } = &e.renderers[0]
    else {
        panic!()
    };
    assert_eq!(*blend, concordia_sparx::format::Blend::AlphaClip);
    assert_eq!(*lighting, concordia_sparx::format::Lighting::Lit);
}

/// M21 21.75: a `PlaneMesh` draw pass draws as a blended mesh with its material's blend and
/// proximity fade, a `CurveXYZTexture` scale curve scales each axis, and a looping emitter's
/// explosiveness spawns per-cycle bursts.
const MESHED: &str = r#"[gd_scene format=3]

[sub_resource type="Curve" id="Curve_x"]
_data = [Vector2(0, 0), 0.0, 0.0, 0, 0, Vector2(1, 1), 0.0, 0.0, 0, 0]
point_count = 2

[sub_resource type="Curve" id="Curve_y"]
_data = [Vector2(0, 0.25), 0.0, 0.0, 0, 0, Vector2(1, 0.25), 0.0, 0.0, 0, 0]
point_count = 2

[sub_resource type="CurveXYZTexture" id="CurveXYZTexture_aura"]
curve_x = SubResource("Curve_x")
curve_y = SubResource("Curve_y")

[sub_resource type="ParticleProcessMaterial" id="ParticleProcessMaterial_aura"]
scale_curve = SubResource("CurveXYZTexture_aura")

[sub_resource type="StandardMaterial3D" id="StandardMaterial3D_glow"]
transparency = 1
shading_mode = 0
proximity_fade_enabled = true
proximity_fade_distance = 0.5

[sub_resource type="PlaneMesh" id="PlaneMesh_glow"]
material = SubResource("StandardMaterial3D_glow")

[node name="Fx" type="Node3D"]

[node name="Aura" type="GPUParticles3D" parent="."]
amount = 10
lifetime = 2.0
explosiveness = 0.5
process_material = SubResource("ParticleProcessMaterial_aura")
draw_pass_1 = SubResource("PlaneMesh_glow")
"#;

#[test]
fn plane_mesh_particles_draw_blended_meshes_scaled_per_axis() {
    let p = Project::new();
    p.write("scenes/meshed.tscn", MESHED);
    let doc = p.read();
    let fx = scene(&doc, "scenes/meshed.tscn");
    let IxComponent::Particles(aura) = component(node(fx, "Aura"), "Particles") else {
        unreachable!()
    };
    assert!(aura.mesh.is_some(), "the plane is the particle mesh");
    assert!(aura.material.is_some(), "the plane's material");
    assert_eq!(aura.size, [1.0, 1.0], "a mesh draws at its own size");
    assert_eq!(aura.soft_fade, 0.5);
    assert!(aura.scale_curve.is_empty());
    assert_eq!(aura.scale_curve_axes.first(), Some(&[0.0, 0.0, 0.25, 1.0]));
    assert_eq!(aura.scale_curve_axes.last(), Some(&[1.0, 1.0, 0.25, 1.0]));
    let entries = &doc.report.entries;
    for key in ["draw_pass_1", "process_material/scale_curve"] {
        assert!(
            !reported(entries, "Aura", key, Severity::Approximated),
            "{key} maps"
        );
    }

    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let lowered = &plan.report.entries;
    let s = read_scene(&plan, "meshed");
    let (_, effect) = effect_of(&plan, &s, "Aura");
    let e = &effect.emitters["main"];
    let RendererDesc::Mesh {
        blend, soft_fade, ..
    } = &e.renderers[0]
    else {
        panic!("{:?}", e.renderers)
    };
    assert_eq!(*blend, concordia_sparx::format::Blend::PremultipliedAlpha);
    assert_eq!(*soft_fade, Some(0.5));
    assert!(!reported(
        lowered,
        "Aura",
        "mesh_blend",
        Severity::Approximated
    ));
    // Ten particles over the first second of each 2 s cycle.
    assert_eq!(e.spawn.len(), 10, "{:?}", e.spawn);
    assert_eq!(
        e.spawn[3],
        SpawnRule::Burst {
            at: 0.3,
            count: 1,
            every: Some(2.0),
            most: None
        }
    );
    // A unit base size, scaled per axis over life.
    module(&e.spawn_stack, "init_size");
    let scale = module(&e.update_stack, "scale_size");
    let factor = concordia_sparx::interface::parse_curve(curve_arg(scale, "factor")).unwrap();
    let mid = factor.eval(0.5);
    assert!(
        (mid[0] - 0.5).abs() < 1e-3 && (mid[1] - 0.25).abs() < 1e-3,
        "{mid:?}"
    );
}

/// M21 21.51: a particle node's `speed_scale` runs its effect's clock (Niagara's time
/// dilation), unreported; 1 is no scale.
#[test]
fn particle_speed_scale_maps_to_the_emitters_time_scale() {
    let p = Project::new();
    p.write(
        "scenes/fast.tscn",
        r#"[gd_scene format=3]

[sub_resource type="ParticleProcessMaterial" id="ParticleProcessMaterial_p"]
gravity = Vector3(0, -1, 0)

[node name="Fx" type="Node3D"]

[node name="Fast" type="GPUParticles3D" parent="."]
speed_scale = 1.5
process_material = SubResource("ParticleProcessMaterial_p")

[node name="Plain" type="CPUParticles3D" parent="."]
speed_scale = 1.0
"#,
    );
    let doc = p.read();
    let fx = scene(&doc, "scenes/fast.tscn");
    let scale = |name: &str| match component(node(fx, name), "Particles") {
        IxComponent::Particles(p) => p.time_scale,
        _ => unreachable!(),
    };
    assert_eq!(scale("Fast"), Some(1.5));
    assert_eq!(scale("Plain"), None);
    assert!(
        !doc.report
            .entries
            .iter()
            .any(|e| e.source_ref.property_path.ends_with("speed_scale")),
        "{:#?}",
        doc.report.entries
    );
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let s = read_scene(&plan, "fast");
    let (_, effect) = effect_of(&plan, &s, "Fast");
    assert_eq!(
        effect.emitters.values().next().unwrap().time_scale,
        Some(1.5)
    );
}

const RAIN: &str = r#"[gd_scene format=3]

[sub_resource type="ParticleProcessMaterial" id="ParticleProcessMaterial_rain"]
gravity = Vector3(0, -9.8, 0)
collision_mode = 2
collision_use_scale = true

[sub_resource type="ParticleProcessMaterial" id="ParticleProcessMaterial_hail"]
collision_mode = 1
collision_bounce = 0.4
collision_friction = 0.25

[node name="Weather" type="Node3D"]

[node name="Rain" type="GPUParticles3D" parent="."]
process_material = SubResource("ParticleProcessMaterial_rain")

[node name="Hail" type="GPUParticles3D" parent="."]
process_material = SubResource("ParticleProcessMaterial_hail")

[node name="Ground" type="GPUParticlesCollisionHeightField3D" parent="."]
size = Vector3(40, 10, 40)
follow_camera_enabled = true
"#;

/// M21 21.53 (gap 65): hide-on-contact and rigid collision become scene-depth collision
/// (`collide_depth`, Niagara's GPU default; kill on contact for hide-on-contact), the camera-following
/// heightfield is noted, and the emitters stay in world space.
#[test]
fn particle_collision_maps_to_scene_depth_with_kill_on_contact() {
    let p = Project::new();
    p.write("scenes/weather.tscn", RAIN);
    let doc = p.read();
    let weather = scene(&doc, "scenes/weather.tscn");
    let force = |name: &str| {
        let IxComponent::Particles(e) = component(node(weather, name), "Particles") else {
            unreachable!()
        };
        e.forces.clone()
    };
    assert_eq!(
        force("Rain"),
        [IxParticleForce::SceneDepth {
            restitution: 0.0,
            friction: 0.0,
            thickness: 0.0,
            kill: true
        }]
    );
    assert_eq!(
        force("Hail"),
        [IxParticleForce::SceneDepth {
            restitution: 0.4,
            friction: 0.25,
            thickness: 0.0,
            kill: false
        }]
    );
    let entries = &doc.report.entries;
    for (at, what) in [
        ("Rain", "process_material/collision_mode"),
        ("Rain", "process_material/collision_use_scale"),
        ("Ground", "particle_collider"),
    ] {
        assert_reported(entries, at, what, Severity::Approximated);
    }

    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let s = read_scene(&plan, "weather");
    let (_, rain) = effect_of(&plan, &s, "Rain");
    let e = rain.emitters.values().next().unwrap();
    let depth = module(&e.update_stack, "collide_depth");
    assert_eq!(lit(depth, "kill"), Value::U32(1));
    assert_eq!(e.sim_space, SimSpace::World, "scene depth is in the world");
    let (_, hail) = effect_of(&plan, &s, "Hail");
    let e = hail.emitters.values().next().unwrap();
    let depth = module(&e.update_stack, "collide_depth");
    assert_eq!(lit(depth, "restitution"), Value::F32(0.4));
    assert_eq!(lit(depth, "friction"), Value::F32(0.25));
    assert!(!args(depth).contains_key("kill"), "bounces by default");
}

const SUB_EMITTERS: &str = r#"[gd_scene format=3]

[sub_resource type="ParticleProcessMaterial" id="ParticleProcessMaterial_shell"]
gravity = Vector3(0, -9.8, 0)
collision_mode = 2
sub_emitter_mode = 3
sub_emitter_amount_at_collision = 5
sub_emitter_keep_velocity = true

[sub_resource type="ParticleProcessMaterial" id="ParticleProcessMaterial_spark"]
sub_emitter_mode = 2
sub_emitter_amount_at_end = 3

[sub_resource type="ParticleProcessMaterial" id="ParticleProcessMaterial_comet"]
sub_emitter_mode = 1
sub_emitter_frequency = 30.0

[sub_resource type="ParticleProcessMaterial" id="ParticleProcessMaterial_starter"]
sub_emitter_mode = 4

[sub_resource type="ParticleProcessMaterial" id="ParticleProcessMaterial_pop"]
initial_velocity_min = 1.0
initial_velocity_max = 2.0

[node name="Fireworks" type="Node3D"]

[node name="Shell" type="GPUParticles3D" parent="."]
amount = 4
sub_emitter = NodePath("../Flash")
process_material = SubResource("ParticleProcessMaterial_shell")

[node name="Flash" type="GPUParticles3D" parent="."]
amount = 40
emitting = false
process_material = SubResource("ParticleProcessMaterial_pop")

[node name="Spark" type="GPUParticles3D" parent="."]
amount = 6
sub_emitter = NodePath("Pop")
process_material = SubResource("ParticleProcessMaterial_spark")

[node name="Pop" type="GPUParticles3D" parent="Spark"]
amount = 30
process_material = SubResource("ParticleProcessMaterial_pop")

[node name="Comet" type="GPUParticles3D" parent="."]
sub_emitter = NodePath("../Tail")
process_material = SubResource("ParticleProcessMaterial_comet")

[node name="Tail" type="GPUParticles3D" parent="."]
process_material = SubResource("ParticleProcessMaterial_pop")

[node name="Starter" type="GPUParticles3D" parent="."]
sub_emitter = NodePath("../Unused")
process_material = SubResource("ParticleProcessMaterial_starter")

[node name="Unused" type="GPUParticles3D" parent="."]
process_material = SubResource("ParticleProcessMaterial_pop")
"#;

/// M21 21.56: a `GPUParticles3D`'s `sub_emitter` merges into its effect as an emitter spawning at
/// its particles' collisions, deaths or live particles (Niagara's collision, death and location
/// event handlers), and the sub-emitter node draws nothing of its own; `SUB_EMITTER_AT_START` is
/// reported.
#[test]
fn sub_emitters_merge_into_their_parents_effect_as_event_spawned_emitters() {
    use concordia_sparx::format::SourceEvent;
    let p = Project::new();
    p.write("scenes/fireworks.tscn", SUB_EMITTERS);
    let doc = p.read();
    let fx = scene(&doc, "scenes/fireworks.tscn");
    let IxComponent::ParticleSystem(shell) = component(node(fx, "Shell"), "ParticleSystem") else {
        unreachable!()
    };
    let names: Vec<&str> = shell.emitters.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["Shell", "Flash"]);
    assert_eq!(
        shell.emitters[1].spawn,
        Some(IxSpawn::FromEmitter {
            emitter: "Shell".to_owned(),
            count: 5,
            on: IxSpawnEvent::Collision
        })
    );
    assert_eq!(shell.emitters[1].amount, 40);
    for sub in ["Flash", "Spark/Pop", "Tail"] {
        assert!(
            !node(fx, sub).components.iter().any(|c| matches!(
                c,
                IxComponent::Particles(_) | IxComponent::ParticleSystem(_)
            )),
            "{sub} draws through its parent"
        );
    }
    assert!(
        node(fx, "Unused")
            .components
            .iter()
            .any(|c| matches!(c, IxComponent::Particles(_))),
        "an unmapped mode leaves the other node alone"
    );
    let entries = &doc.report.entries;
    assert_reported(
        entries,
        "Shell",
        "process_material/sub_emitter_keep_velocity",
        Severity::Approximated,
    );
    assert_reported(
        entries,
        "Comet",
        "process_material/sub_emitter_frequency",
        Severity::Approximated,
    );
    assert_reported(
        entries,
        "Starter",
        "process_material/sub_emitter_mode",
        Severity::Dropped,
    );
    assert_reported(entries, "Flash", "sub_emitter", Severity::Info);

    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let s = read_scene(&plan, "fireworks");
    let on = |name: &str, sub: &str| {
        let (_, effect) = effect_of(&plan, &s, name);
        assert_eq!(effect.emitters.len(), 2, "{name}");
        let e = &effect.emitters[sub];
        let source = effect.emitters.keys().find(|k| *k != sub).unwrap();
        assert_eq!(e.source(), Some(source.as_str()));
        (e.source_event(), e.per_source())
    };
    assert_eq!(on("Shell", "Flash"), (SourceEvent::Collision, 5));
    assert_eq!(on("Spark", "Pop"), (SourceEvent::Death, 3));
    assert_eq!(on("Comet", "Tail"), (SourceEvent::Location, 1));
}

/// M21 21.94: an additive sprite (`blend_mode` Add, transparency off) casts its quad as Godot
/// casts it; an alpha-blended one casts nothing (Godot: `TRANSPARENCY_ALPHA` "disables shadow
/// casting"); a sphere scaled per axis keeps its scale; `randomness` slips the emission times
/// and has no effect on a fully explosive emitter.
#[test]
fn additive_shadows_shape_scale_and_emission_randomness_map() {
    let p = Project::new();
    p.write(
        "scenes/glow.tscn",
        r#"[gd_scene format=3]

[sub_resource type="ParticleProcessMaterial" id="ParticleProcessMaterial_p"]
emission_shape = 1
emission_sphere_radius = 0.5
emission_shape_scale = Vector3(0.5, 1, 0.5)

[sub_resource type="StandardMaterial3D" id="StandardMaterial3D_add"]
blend_mode = 1
shading_mode = 0

[sub_resource type="StandardMaterial3D" id="StandardMaterial3D_alpha"]
transparency = 1
shading_mode = 0

[sub_resource type="QuadMesh" id="QuadMesh_q"]

[node name="Fx" type="Node3D"]

[node name="Glow" type="GPUParticles3D" parent="."]
randomness = 0.7
material_override = SubResource("StandardMaterial3D_add")
process_material = SubResource("ParticleProcessMaterial_p")
draw_pass_1 = SubResource("QuadMesh_q")

[node name="Mist" type="GPUParticles3D" parent="."]
explosiveness = 1.0
one_shot = true
randomness = 1.0
material_override = SubResource("StandardMaterial3D_alpha")
process_material = SubResource("ParticleProcessMaterial_p")
draw_pass_1 = SubResource("QuadMesh_q")
"#,
    );
    let doc = p.read();
    let fx = scene(&doc, "scenes/glow.tscn");
    let particles = |name: &str| match component(node(fx, name), "Particles") {
        IxComponent::Particles(p) => p.clone(),
        _ => unreachable!(),
    };
    let (glow, mist) = (particles("Glow"), particles("Mist"));
    assert!(
        glow.cast_shadows,
        "an additive material with transparency off casts"
    );
    assert!(
        !mist.cast_shadows,
        "an alpha-blended material casts nothing"
    );
    assert_eq!(glow.emission_scale, Some([0.5, 1.0, 0.5]));
    assert!(matches!(glow.emission, IxEmission::Sphere { radius, .. } if radius == 0.5));
    assert_eq!((glow.randomness, mist.randomness), (0.7, 0.0));
    let entries = &doc.report.entries;
    assert_reported(entries, "Mist", "randomness", Severity::Info);
    for feature in ["randomness", "emission_shape_scale", "cast_shadows"] {
        assert!(
            !entries
                .iter()
                .any(|e| e.feature == feature && e.severity == Severity::Approximated),
            "{feature} is exact: {entries:#?}"
        );
    }

    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    assert!(
        !plan
            .report
            .entries
            .iter()
            .any(|e| e.feature == "cast_shadows"),
        "additive sprites cast"
    );
    let s = read_scene(&plan, "glow");
    let (_, effect) = effect_of(&plan, &s, "Glow");
    let e = effect.emitters.values().next().unwrap();
    assert!(matches!(e.spawn[0], SpawnRule::Rate { jitter, .. } if (jitter - 0.7).abs() < 1e-6));
    let spawn = module(&e.spawn_stack, "spawn_sphere");
    assert_eq!(lit(spawn, "scale"), Value::Float3([0.5, 1.0, 0.5]));
    assert!(matches!(
        e.renderers[0],
        RendererDesc::Sprite {
            cast_shadows: true,
            blend: concordia_sparx::format::Blend::Additive,
            ..
        }
    ));
}
