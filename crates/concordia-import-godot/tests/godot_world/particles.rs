//! Particles (M11 V11): `GPUParticles3D` with a `ParticleProcessMaterial`, and
//! `CPUParticles3D`, become `.vfx.ron` effects built from Sparx's built-in modules; parameters
//! no module expresses are reported.

use std::collections::BTreeMap;

use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;
use concordia_sparx::engine::VfxEffect;
use concordia_sparx::format::{ModuleUse, ParamValue, RendererDesc, SimSpace, SpawnRule, Value};
use concordia_sparx::{Effect, NoAssetModules, read_effect_with};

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
emission_shape = 6
turbulence_enabled = true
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

/// The effect the entity named `name` plays, read and validated against the built-ins.
fn effect_of(plan: &ImportPlan, s: &concordia_scene::SceneDoc, name: &str) -> (VfxEffect, Effect) {
    let vfx: VfxEffect = get(entity(s, name), "VfxEffect");
    let text = text(plan, &path_of(plan, &vfx.effect));
    let effect = read_effect_with(text, &NoAssetModules)
        .unwrap_or_else(|d| panic!("{name}'s effect is invalid: {d:#?}\n{text}"));
    (vfx, effect)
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
            radius: 0.3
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
    assert_eq!(e.spawn, [SpawnRule::Burst { at: 0.0, count: 10 }]);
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
        "process_material/turbulence_enabled",
        "process_material/angular_velocity_min",
        "process_material/hue_variation_min",
        "process_material/collision_mode",
        "process_material/sub_emitter_mode",
    ] {
        assert_reported(entries, "Odd", param, Severity::Dropped);
    }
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
    assert_eq!(raw["turbulence_enabled"], true);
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
