//! Unreal components → interchange components, one mapper per class family.

use std::f64::consts::PI;

use concordia_interchange::{
    IxBody, IxBodyKind, IxCamera, IxCollider, IxCombine, IxComponent, IxEnvironment, IxFog, IxId,
    IxLight, IxLightIntensity, IxLightKind, IxLightUnit, IxMeshRef, IxNode, IxPhysicsMaterial,
    IxPost, IxProjection, IxShape, IxShapeAxis, IxSky, IxTrs, ReportCategory, Severity,
};
use glam::{DAffine3, DQuat, DVec3};
use serde_json::Value;

use crate::engine_ref;
use crate::level::{Component, Cx, Out, Props};
use crate::report::At;

/// Unreal's collision object channels, as engine layers (by index).
pub(crate) const LAYER_NAMES: [&str; 6] = [
    "WorldStatic",
    "WorldDynamic",
    "Pawn",
    "PhysicsBody",
    "Vehicle",
    "Destructible",
];

/// Unitless intensity per candela (Unreal's "1 cd = 625 unitless").
const UNITLESS_PER_CANDELA: f64 = 625.0;
/// Unreal's near clip plane (cm).
const NEAR_CM: f64 = 10.0;
/// The far plane used for Unreal's infinite one (cm).
const FAR_CM: f64 = 1.0e7;

/// Maps one component by class; `actor` is the actor record (landscapes read it).
pub(crate) fn map(c: &Component<'_>, actor: Option<&Value>, cx: &mut Cx<'_>) -> Out {
    let _ = actor;
    let mut out = Out {
        hidden: hidden(&c.props),
        ..Out::default()
    };
    match c.class {
        "SceneComponent" => {}
        "StaticMeshComponent" => static_mesh(c, false, cx, &mut out),
        "InstancedStaticMeshComponent" | "HierarchicalInstancedStaticMeshComponent" => {
            static_mesh(c, true, cx, &mut out)
        }
        "SkeletalMeshComponent" => skeletal_mesh(c, cx, &mut out),
        "BoxComponent" | "SphereComponent" | "CapsuleComponent" => shape(c, cx, &mut out),
        "DirectionalLightComponent"
        | "PointLightComponent"
        | "SpotLightComponent"
        | "RectLightComponent" => light(c, cx, &mut out),
        "CameraComponent" | "CineCameraComponent" => camera(c, cx, &mut out),
        "AudioComponent" => audio(c, cx, &mut out),
        "SkyLightComponent" => sky_light(c, cx, &mut out),
        "ExponentialHeightFogComponent" => height_fog(c, cx, &mut out),
        "BrushComponent" => {
            consume_all(c);
            cx.report.add(
                Severity::Info,
                ReportCategory::Component,
                &c.at,
                "brush",
                "a volume's brush is its bounds; the engine has no volume shapes, so it is not \
                 carried",
            );
        }
        "LandscapeComponent" | "LandscapeHeightfieldCollisionComponent" => {
            consume_all(c);
            cx.report.add(
                Severity::Info,
                ReportCategory::Terrain,
                &c.at,
                "landscape_component",
                "landscape components are rebuilt from the landscape's maps",
            );
        }
        _ => unknown(c, &mut out),
    }
    out
}

/// Marks every property read, returning what was unread.
fn consume_all(c: &Component<'_>) -> serde_json::Map<String, Value> {
    let rest = c.props.leftovers();
    for k in rest.keys() {
        let _ = c.props.get(k);
    }
    rest
}

/// A class with no mapper: all its properties, kept as one `Unknown`.
fn unknown(c: &Component<'_>, out: &mut Out) {
    let raw = Value::Object(consume_all(c));
    out.components.push(IxComponent::Unknown {
        source_type: c.class.to_owned(),
        raw,
    });
}

/// A sky light: the environment's sky, its intensity the unitless energy.
fn sky_light(c: &Component<'_>, cx: &mut Cx<'_>, out: &mut Out) {
    let color = color(c).unwrap_or([1.0; 3]);
    light_extras(c, cx);
    sky_indirect(c, cx);
    c.props.consume(&["cast_shadows", "real_time_capture"]);
    let source = c.props.str("source_type").unwrap_or("SLS_CAPTURED_SCENE");
    let cubemap = c.props.str("cubemap");
    cx.report.add(
        Severity::Approximated,
        ReportCategory::Environment,
        &c.at.with("source_type"),
        "sky_capture",
        format!(
            "the sky light's {source} ({}) is not carried; a uniform sky of its colour lights the scene",
            cubemap.unwrap_or("no cubemap")
        ),
    );
    out.components.push(IxComponent::Environment(IxEnvironment {
        fog: None,
        sky: Some(IxSky {
            panorama: None,
            color: color.map(f64::from),
            energy: c.props.f64("intensity").unwrap_or(1.0),
            background: false,
            material: None,
            background_color: None,
        }),
        post: None,
        post_priority: 0.0,
        ..Default::default()
    }));
}

/// A sky light's indirect lighting intensity: the sky has no indirect share, so it is reported.
fn sky_indirect(c: &Component<'_>, cx: &mut Cx<'_>) {
    let Some(v) = c.props.f64("indirect_lighting_intensity") else {
        return;
    };
    if v != 1.0 {
        cx.report.add(
            Severity::Approximated,
            ReportCategory::Light,
            &c.at.with("indirect_lighting_intensity"),
            "indirect_lighting_intensity",
            format!("the sky light's indirect lighting intensity {v} is not carried (1 is used)"),
        );
    }
}

/// Exponential height fog: Unreal's density and falloff factors read per metre, at the actor's
/// height.
fn height_fog(c: &Component<'_>, cx: &mut Cx<'_>, out: &mut Out) {
    let per_metre = cx.metres_per_unit;
    let albedo = c
        .props
        .get("fog_inscattering_luminance")
        .and_then(|v| serde_json::from_value::<[f64; 4]>(v.clone()).ok())
        .map(|[r, g, b, _]| [r, g, b].map(|v| v.clamp(0.0, 1.0)))
        .unwrap_or([1.0; 3]);
    c.props
        .consume(&["fog_max_opacity", "start_distance", "enable_volumetric_fog"]);
    cx.report.add(
        Severity::Approximated,
        ReportCategory::Environment,
        &c.at.with("fog_density"),
        "fog_scale",
        "Unreal documents fog density and height falloff as factors; they are read as per-metre \
         coefficients at the actor's height, and max opacity, start distance and volumetric fog \
         are not carried",
    );
    out.components.push(IxComponent::Environment(IxEnvironment {
        fog: Some(IxFog {
            density: c.props.f64("fog_density").unwrap_or(0.02) * per_metre,
            albedo,
            anisotropy: 0.0,
            height_falloff: c.props.f64("fog_height_falloff").unwrap_or(0.2) * per_metre,
            base_height: c.height,
            ambient_scale: None,
        }),
        sky: None,
        post: None,
        post_priority: 0.0,
        ..Default::default()
    }));
}

/// Whether a scene component is hidden in game (`bHiddenInGame`, or `bVisible` false).
pub(crate) fn hidden(props: &Props<'_>) -> bool {
    let (in_game, visible) = (props.bool("hidden_in_game"), props.bool("visible"));
    in_game == Some(true) || visible == Some(false)
}

fn mobility<'a>(c: &Component<'a>) -> &'a str {
    c.props.str("mobility").unwrap_or("STATIC")
}

// ---------------------------------------------------------------------------------------------
// Meshes

/// The node that draws a GLB: a child of the component's node, turned onto Unreal's axes.
fn glb_node(c: &Component<'_>, component: IxComponent, cx: &Cx<'_>) -> IxNode {
    IxNode {
        id: IxId::new(format!("{}#glb", c.node_id)),
        name: format!("{}#glb", c.name),
        parent: Some(IxId::new(c.node_id.clone())),
        transform: cx.glb_node,
        active: true,
        visible: true,
        tags: Vec::new(),
        layer: None,
        collision: None,
        pickable: true,
        components: vec![component],
        prefab_instance: None,
        instance_of: Vec::new(),
    }
}

/// The first mesh part of a model (its mesh and material sub-paths).
fn first_part(asset: &str, at: &At, cx: &mut Cx<'_>) -> Option<(String, Option<String>)> {
    let outline = cx.outline(asset, at)?;
    outline
        .tree
        .nodes
        .iter()
        .find_map(|n| n.parts.first())
        .map(|p| (p.mesh.clone(), p.material.clone()))
}

fn static_mesh(c: &Component<'_>, instanced: bool, cx: &mut Cx<'_>, out: &mut Out) {
    let cast_shadows = c.props.bool("cast_shadow").unwrap_or(true);
    let materials: Vec<String> = c
        .props
        .get("materials")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|m| m.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    c.props.consume(&["override_materials"]);
    let instances = instances(c, cx);
    let Some(mesh) = c.props.str("static_mesh") else {
        cx.report.add(
            Severity::Dropped,
            ReportCategory::Component,
            &c.at.with("static_mesh"),
            "mesh",
            "the component has no mesh",
        );
        body_and_collision(c, Vec::new(), None, cx, out);
        return;
    };
    if let Some(path) = engine_ref::engine_path(mesh) {
        engine_mesh(c, path, &materials, cast_shadows, instances, cx, out);
        return;
    }
    let asset = format!("unreal:{mesh}");
    let Some((sub_path, baked)) = first_part(&asset, &c.at, cx) else {
        body_and_collision(c, Vec::new(), None, cx, out);
        return;
    };
    let mesh_ref = IxMeshRef {
        asset: IxId::new(asset.clone()),
        sub_path,
    };
    let baked = baked.map(|sub_path| IxMeshRef {
        asset: IxId::new(asset.clone()),
        sub_path,
    });
    let ids = mesh_materials(c, &materials, baked, cx);
    let correction = cx.glb_node;
    let component = match instances {
        Some(list) => IxComponent::instanced_mesh(
            mesh_ref,
            ids,
            list.iter().map(|t| conjugate(t, &correction)).collect(),
            cast_shadows,
        ),
        None if instanced => IxComponent::instanced_mesh(mesh_ref, ids, Vec::new(), cast_shadows),
        None => IxComponent::MeshRenderer {
            mesh: mesh_ref,
            materials: ids,
            cast_shadows,
        },
    };
    if instanced {
        instance_report(c, cx);
    }
    out.children.push(glb_node(c, component, cx));
    let (shapes, material) = match cx.bundle.meshes.get(mesh) {
        Some(info) => (
            body_shapes(&info.body_setup, mesh, c, cx),
            info.body_setup.phys_material.clone(),
        ),
        None => {
            cx.report.add(
                Severity::Dropped,
                ReportCategory::Physics,
                &c.at.with("static_mesh"),
                "body_setup",
                format!("{mesh} has no mesh_info sidecar; it has no collision"),
            );
            (Vec::new(), None)
        }
    };
    body_and_collision(c, shapes, material, cx, out);
}

/// The material ids of a mesh's slots (engine materials are left to the engine's default).
fn mesh_materials(
    c: &Component<'_>,
    materials: &[String],
    baked: Option<IxMeshRef>,
    cx: &mut Cx<'_>,
) -> Vec<IxId> {
    let mut ids = Vec::new();
    for m in materials {
        match engine_ref::engine_path(m) {
            Some(path) => engine_ref::report(
                &mut cx.report,
                &c.at.with("materials"),
                path,
                "the engine's default material",
            ),
            None => ids.push(cx.material(m, baked.clone())),
        }
    }
    ids
}

#[allow(clippy::too_many_arguments)]
fn engine_mesh(
    c: &Component<'_>,
    path: &str,
    materials: &[String],
    cast_shadows: bool,
    instances: Option<Vec<IxTrs>>,
    cx: &mut Cx<'_>,
    out: &mut Out,
) {
    let at = c.at.with("static_mesh");
    let Some((builtin, collision)) = engine_ref::mesh(path) else {
        cx.report.add(
            Severity::Dropped,
            ReportCategory::Asset,
            &at,
            "engine_ref",
            format!(
                "{path} is engine content with no engine built-in; the component draws nothing"
            ),
        );
        body_and_collision(c, Vec::new(), None, cx, out);
        return;
    };
    engine_ref::report(&mut cx.report, &at, path, builtin);
    let mesh = IxMeshRef {
        asset: IxId::new(builtin),
        sub_path: String::new(),
    };
    let ids = mesh_materials(c, materials, None, cx);
    out.components.push(match instances {
        Some(instances) => IxComponent::instanced_mesh(mesh, ids, instances, cast_shadows),
        None => IxComponent::MeshRenderer {
            mesh,
            materials: ids,
            cast_shadows,
        },
    });
    let shapes = collision.into_iter().map(Shape::centred).collect();
    body_and_collision(c, shapes, None, cx, out);
}

/// Instance transforms, relative to the component (an exporter addition: `instances`).
fn instances(c: &Component<'_>, cx: &mut Cx<'_>) -> Option<Vec<IxTrs>> {
    let raw = c.props.get("instances")?;
    match serde_json::from_value::<Vec<IxTrs>>(raw.clone()) {
        Ok(list) => Some(list),
        Err(e) => {
            cx.report.add(
                Severity::Dropped,
                ReportCategory::Component,
                &c.at.with("instances"),
                "instances",
                format!("instances are not a list of transforms: {e}"),
            );
            None
        }
    }
}

fn instance_report(c: &Component<'_>, cx: &mut Cx<'_>) {
    if c.props.get("instances").is_none() {
        cx.report.add(
            Severity::NeedsAgent,
            ReportCategory::Component,
            &c.at.with("instances"),
            "instances",
            format!(
                "{} lists no instance transforms (bundles before 1.2 have none); the mesh has no copies",
                c.class
            ),
        );
    }
}

/// `t` re-expressed for a node under the GLB correction `k`: k⁻¹ · t · k.
fn conjugate(t: &IxTrs, k: &IxTrs) -> IxTrs {
    let m = |t: &IxTrs| {
        DAffine3::from_scale_rotation_translation(
            DVec3::from(t.scale),
            DQuat::from_array(t.rotation),
            DVec3::from(t.translation),
        )
    };
    let (s, r, p) = (m(k).inverse() * m(t) * m(k)).to_scale_rotation_translation();
    IxTrs {
        translation: p.to_array(),
        rotation: r.normalize().to_array(),
        scale: s.to_array(),
    }
}

fn skeletal_mesh(c: &Component<'_>, cx: &mut Cx<'_>, out: &mut Out) {
    c.props.consume(&["animation_mode"]);
    let Some(mesh) = c.props.str("skeletal_mesh_asset") else {
        cx.report.add(
            Severity::Dropped,
            ReportCategory::Component,
            &c.at,
            "mesh",
            "the skeletal mesh component has no mesh",
        );
        return;
    };
    if let Some(path) = engine_ref::engine_path(mesh) {
        cx.report.add(
            Severity::Dropped,
            ReportCategory::Asset,
            &c.at,
            "engine_ref",
            format!(
                "{path} is engine content with no engine built-in; the component draws nothing"
            ),
        );
        return;
    }
    let asset = format!("unreal:{mesh}");
    let Some((sub_path, _)) = first_part(&asset, &c.at, cx) else {
        return;
    };
    let component = IxComponent::SkinnedMesh {
        mesh: IxMeshRef {
            asset: IxId::new(asset),
            sub_path,
        },
        materials: Vec::new(),
        skeleton: None,
        skin: None,
        binds: Vec::new(),
    };
    out.children.push(glb_node(c, component, cx));
    if c.props.str("collision_enabled").unwrap_or("NO_COLLISION") != "NO_COLLISION" {
        cx.report.add(
            Severity::Dropped,
            ReportCategory::Physics,
            &c.at,
            "physics_asset",
            "a skeletal mesh collides through its physics asset, which the bundle doesn't carry",
        );
    }
    c.props.consume(&PRIMITIVE_BODY);
}

// ---------------------------------------------------------------------------------------------
// Collision and bodies

/// A collision shape with its local placement (document units, unscaled).
pub(crate) struct Shape {
    shape: IxShape,
    center: [f64; 3],
    rotation: [f64; 4],
}

impl Shape {
    fn centred(shape: IxShape) -> Self {
        Self {
            shape,
            center: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
        }
    }
}

/// A mesh's collision: complex-as-simple → its triangles; otherwise its simple shapes.
fn body_shapes(
    b: &crate::sidecar::BodySetup,
    mesh: &str,
    c: &Component<'_>,
    cx: &mut Cx<'_>,
) -> Vec<Shape> {
    let at = c.at.with("body_setup");
    if b.collision_trace_flag == "CTF_USE_COMPLEX_AS_SIMPLE" {
        let glb = cx
            .bundle
            .meshes
            .get(mesh)
            .map(|m| m.glb.clone())
            .unwrap_or_default();
        let read = std::fs::read(cx.bundle.path(&glb))
            .map_err(|e| e.to_string())
            .and_then(|bytes| crate::glb::triangles(&bytes, &cx.glb));
        return match read {
            Ok((vertices, indices)) => {
                vec![Shape::centred(IxShape::Triangles { vertices, indices })]
            }
            Err(why) => {
                cx.report.add(
                    Severity::Dropped,
                    ReportCategory::Physics,
                    &at,
                    "complex_as_simple",
                    format!("{mesh}'s triangles can't be read ({why}); it has no collision"),
                );
                Vec::new()
            }
        };
    }
    let mut out: Vec<Shape> = Vec::new();
    for x in &b.boxes {
        out.push(Shape {
            shape: IxShape::Box {
                half_extents: [x.x / 2.0, x.y / 2.0, x.z / 2.0],
            },
            center: x.center,
            rotation: x.rotation,
        });
    }
    for s in &b.spheres {
        out.push(Shape {
            shape: IxShape::Sphere { radius: s.radius },
            center: s.center,
            rotation: [0.0, 0.0, 0.0, 1.0],
        });
    }
    for s in &b.sphyls {
        out.push(Shape {
            shape: IxShape::Capsule {
                radius: s.radius,
                half_height: s.length / 2.0,
                axis: IxShapeAxis::Z,
            },
            center: s.center,
            rotation: s.rotation,
        });
    }
    for (i, convex) in b.convex.iter().enumerate() {
        let points: Option<Vec<[f64; 3]>> = convex
            .get("vertices")
            .and_then(|v| serde_json::from_value(v.clone()).ok());
        match points {
            Some(points) if points.len() >= 4 => {
                out.push(Shape::centred(IxShape::ConvexPoints { points }))
            }
            _ => cx.report.add(
                Severity::Dropped,
                ReportCategory::Physics,
                &at.with(&format!("convex[{i}]")),
                "convex",
                "a convex element without at least four `vertices` is not kept",
            ),
        }
    }
    if out.is_empty() && b.collision_trace_flag != "CTF_USE_SIMPLE_AS_COMPLEX" {
        cx.report.add(
            Severity::Info,
            ReportCategory::Physics,
            &at,
            "no_simple_collision",
            format!("{mesh} has no simple collision; Unreal would collide only with traces against its triangles"),
        );
    }
    out
}

/// The body-instance properties of primitive components.
const PRIMITIVE_BODY: [&str; 10] = [
    "collision_profile_name",
    "collision_enabled",
    "simulate_physics",
    "body_instance_phys_material_override",
    "body_instance_override_mass",
    "body_instance_mass_in_kg_override",
    "body_instance_linear_damping",
    "body_instance_angular_damping",
    "body_instance_enable_gravity",
    "mobility",
];

/// Colliders (scaled into the shapes), the physics layer, the physical material and the body.
fn body_and_collision(
    c: &Component<'_>,
    shapes: Vec<Shape>,
    setup_material: Option<String>,
    cx: &mut Cx<'_>,
    out: &mut Out,
) {
    let enabled = c
        .props
        .str("collision_enabled")
        .unwrap_or("QUERY_AND_PHYSICS");
    let profile = c.props.str("collision_profile_name").unwrap_or("Default");
    let collides = enabled != "NO_COLLISION" && profile != "NoCollision";
    let sensor = enabled == "QUERY_ONLY" || profile == "Trigger" || profile.starts_with("Overlap");
    let material = c
        .props
        .str("body_instance_phys_material_override")
        .map(str::to_owned)
        .or(setup_material)
        .and_then(|m| physical_material(&m, &c.at, cx));
    if collides && !shapes.is_empty() {
        out.layer = Some(profile_layer(profile, c, cx));
        for s in shapes {
            out.components.push(IxComponent::Collider(collider(
                s,
                sensor,
                material.clone(),
                c,
                cx,
            )));
        }
    }
    let simulate = c.props.bool("simulate_physics") == Some(true);
    let kind = match (simulate, mobility(c)) {
        (true, _) => IxBodyKind::Dynamic,
        (false, "MOVABLE") => IxBodyKind::Kinematic,
        _ => {
            c.props.consume(&PRIMITIVE_BODY);
            return;
        }
    };
    let mass = match c.props.bool("body_instance_override_mass") {
        Some(true) => c.props.f64("body_instance_mass_in_kg_override"),
        _ => {
            c.props.consume(&["body_instance_mass_in_kg_override"]);
            None
        }
    };
    out.components.push(IxComponent::RigidBody(IxBody {
        kind,
        mass,
        linear_damping: c.props.f64("body_instance_linear_damping").unwrap_or(0.01),
        angular_damping: c.props.f64("body_instance_angular_damping").unwrap_or(0.0),
        gravity_scale: match c.props.bool("body_instance_enable_gravity") {
            Some(false) => 0.0,
            _ => 1.0,
        },
        ccd: false,
        lock_translation: [false; 3],
        lock_rotation: [false; 3],
        inertia: None,
    }));
}

/// A shape scaled by the component's world scale (colliders don't scale with entities).
fn collider(
    s: Shape,
    sensor: bool,
    material: Option<IxId>,
    c: &Component<'_>,
    cx: &mut Cx<'_>,
) -> IxCollider {
    let k = c.world_scale;
    let uniform = (k.x - k.y).abs() < 1e-9 && (k.y - k.z).abs() < 1e-9;
    let mut approx = |what: &str| {
        cx.report.add(
            Severity::Approximated,
            ReportCategory::Physics,
            &c.at.with("collision"),
            what,
            format!(
                "a {what} collider under the non-uniform scale {k} is scaled by its largest axis"
            ),
        )
    };
    let shape = match s.shape {
        IxShape::Box { half_extents } => IxShape::Box {
            half_extents: (DVec3::from(half_extents) * k).to_array(),
        },
        IxShape::Sphere { radius } => {
            if !uniform {
                approx("sphere");
            }
            IxShape::Sphere {
                radius: radius * k.max_element(),
            }
        }
        IxShape::Capsule {
            radius,
            half_height,
            axis,
        } => {
            if (k.x - k.y).abs() > 1e-9 {
                approx("capsule");
            }
            IxShape::Capsule {
                radius: radius * k.x.max(k.y),
                half_height: half_height * k.z,
                axis,
            }
        }
        IxShape::Triangles { vertices, indices } => IxShape::Triangles {
            vertices: vertices
                .iter()
                .map(|v| (DVec3::from(*v) * k).to_array())
                .collect(),
            indices,
        },
        IxShape::ConvexPoints { points } => IxShape::ConvexPoints {
            points: points
                .iter()
                .map(|v| (DVec3::from(*v) * k).to_array())
                .collect(),
        },
        other => other,
    };
    IxCollider {
        shape,
        offset: (DVec3::from(s.center) * k).to_array(),
        is_sensor: sensor,
        material,
        // The shape element's rotation (M21 21.78; Unreal's `FKShapeElem` Rotation).
        rotation: DQuat::from_array(s.rotation).normalize().to_array(),
    }
}

/// The engine layer of a collision profile (its object channel).
fn profile_layer(profile: &str, c: &Component<'_>, cx: &mut Cx<'_>) -> u32 {
    let layer = match profile {
        "BlockAll" | "OverlapAll" | "InvisibleWall" | "Default" => Some(0),
        "BlockAllDynamic"
        | "OverlapAllDynamic"
        | "Trigger"
        | "InvisibleWallDynamic"
        | "IgnoreOnlyPawn"
        | "OverlapOnlyPawn"
        | "UI" => Some(1),
        "Pawn" | "Spectator" | "CharacterMesh" => Some(2),
        "PhysicsActor" => Some(3),
        "Vehicle" => Some(4),
        "Destructible" => Some(5),
        _ => None,
    };
    layer.unwrap_or_else(|| {
        cx.report.fallback(
            Severity::Approximated,
            ReportCategory::Physics,
            &c.at.with("collision_profile_name"),
            "collision_profile",
            format!("collision profile {profile:?} is not one of Unreal's built-in profiles; WorldStatic is used"),
            "layer 0 (WorldStatic)",
        );
        0
    })
}

/// A physical material's id, added to the document on first use.
fn physical_material(path: &str, at: &At, cx: &mut Cx<'_>) -> Option<IxId> {
    if let Some(p) = engine_ref::engine_path(path) {
        engine_ref::report(
            &mut cx.report,
            at,
            p,
            "the engine's default friction and restitution",
        );
        return None;
    }
    let id = format!("unreal:{path}");
    if cx.physics_materials.contains_key(&id) {
        return Some(IxId::new(id));
    }
    let Some(file) = cx.bundle.physical_materials.get(path) else {
        cx.report.add(
            Severity::Dropped,
            ReportCategory::Physics,
            at,
            "physical_material",
            format!("physical material {path} is not in the bundle"),
        );
        return None;
    };
    let p = &file.properties;
    let f = |k: &str, d: f64| p.get(k).and_then(Value::as_f64).unwrap_or(d);
    let combine = |which: &str| -> IxCombine {
        let overridden = p
            .get(&format!("override_{which}_combine_mode"))
            .and_then(Value::as_bool)
            == Some(true);
        match (
            overridden,
            p.get(&format!("{which}_combine_mode"))
                .and_then(Value::as_str),
        ) {
            (true, Some("AVERAGE")) => IxCombine::Average,
            (true, Some("MIN")) => IxCombine::Minimum,
            (true, Some("MAX")) => IxCombine::Maximum,
            (true, Some("MULTIPLY")) => IxCombine::Multiply,
            _ => IxCombine::Default,
        }
    };
    let pm = IxPhysicsMaterial {
        id: IxId::new(id.clone()),
        friction: f("friction", 0.7),
        restitution: f("restitution", 0.3),
        friction_combine: combine("friction"),
        restitution_combine: combine("restitution"),
    };
    let file_at = At::new("", &id);
    if p.get("static_friction")
        .and_then(Value::as_f64)
        .is_some_and(|v| v != 0.0)
    {
        cx.report.add(
            Severity::Approximated,
            ReportCategory::Physics,
            &file_at.with("static_friction"),
            "static_friction",
            "static friction is not carried; the dynamic friction is used",
        );
    }
    if p.get("density").is_some() {
        cx.report.add(
            Severity::Info,
            ReportCategory::Physics,
            &file_at.with("density"),
            "density",
            "density is not carried; bodies use their mass or the engine's default density",
        );
    }
    cx.physics_materials.insert(id.clone(), pm);
    Some(IxId::new(id))
}

/// Box, sphere and capsule components.
fn shape(c: &Component<'_>, cx: &mut Cx<'_>, out: &mut Out) {
    c.props.consume(&["cast_shadow"]);
    let shape = match c.class {
        "BoxComponent" => c
            .props
            .get("box_extent")
            .and_then(|v| serde_json::from_value::<[f64; 3]>(v.clone()).ok())
            .map(|half_extents| IxShape::Box { half_extents }),
        "SphereComponent" => c
            .props
            .f64("sphere_radius")
            .map(|radius| IxShape::Sphere { radius }),
        _ => match (
            c.props.f64("capsule_radius"),
            c.props.f64("capsule_half_height"),
        ) {
            (Some(radius), Some(h)) => Some(IxShape::Capsule {
                radius,
                half_height: (h - radius).max(0.0),
                axis: IxShapeAxis::Z,
            }),
            _ => None,
        },
    };
    let shapes = shape.map(Shape::centred).into_iter().collect();
    body_and_collision(c, shapes, None, cx, out);
}

// ---------------------------------------------------------------------------------------------
// Lights, cameras, sound

/// The light colour (sRGB bytes) as linear RGB.
fn color(c: &Component<'_>) -> Option<[f32; 3]> {
    c.props
        .get("light_color")
        .and_then(|v| serde_json::from_value::<[f64; 4]>(v.clone()).ok())
        .map(|[r, g, b, _]| [linear(r), linear(g), linear(b)])
}

/// sRGB 0–255 to linear.
fn linear(v: f64) -> f32 {
    let c = (v / 255.0).clamp(0.0, 1.0);
    let l = if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    };
    l as f32
}

fn light(c: &Component<'_>, cx: &mut Cx<'_>, out: &mut Out) {
    let color = color(c).unwrap_or([1.0; 3]);
    light_extras(c, cx);
    let value = c.props.f64("intensity").unwrap_or(0.0);
    let range = c.props.f64("attenuation_radius").unwrap_or(1000.0);
    let units = c.props.str("intensity_units").unwrap_or("UNITLESS");
    let (kind, intensity) = match c.class {
        "DirectionalLightComponent" => {
            c.props.consume(&["atmosphere_sun_light"]);
            (
                IxLightKind::Directional,
                IxLightIntensity {
                    value,
                    unit: IxLightUnit::Lux,
                },
            )
        }
        "PointLightComponent" => (
            IxLightKind::Point { range },
            candela(value, units, 4.0 * PI, c, cx),
        ),
        "SpotLightComponent" => {
            let inner = c.props.f64("inner_cone_angle").unwrap_or(0.0).to_radians();
            let outer = c.props.f64("outer_cone_angle").unwrap_or(44.0).to_radians();
            (
                IxLightKind::Spot {
                    range,
                    inner_angle: inner,
                    outer_angle: outer,
                },
                candela(value, units, 2.0 * PI * (1.0 - outer.cos()), c, cx),
            )
        }
        _ => rect(c, value, units, range, cx),
    };
    local_light_extras(c, cx);
    out.components.push(IxComponent::Light(IxLight {
        kind,
        color,
        intensity,
        shadows: c.props.bool("cast_shadows").unwrap_or(true),
        angular_radius: 0.0,
        shadow: None,
        falloff_exponent: None,
        angle_attenuation: None,
        // Indirect Lighting Intensity (M21 21.78).
        indirect_scale: c
            .props
            .f64("indirect_lighting_intensity")
            .filter(|v| v.is_finite())
            .unwrap_or(1.0),
        specular_scale: 1.0,
        volumetric_scale: 1.0,
    }));
}

/// Point and spot intensity as candela: lumens over the light's solid angle, unitless / 625.
fn candela(
    value: f64,
    units: &str,
    solid_angle: f64,
    c: &Component<'_>,
    cx: &mut Cx<'_>,
) -> IxLightIntensity {
    let cd = match units {
        "CANDELAS" => value,
        "LUMENS" => value / solid_angle,
        "UNITLESS" => value / UNITLESS_PER_CANDELA,
        other => {
            cx.report.add(
                Severity::Approximated,
                ReportCategory::Light,
                &c.at.with("intensity_units"),
                "intensity_unit",
                format!("intensity units {other} are read as candela"),
            );
            value
        }
    };
    IxLightIntensity {
        value: cd,
        unit: IxLightUnit::Candela,
    }
}

/// A rect light: a spot covering the hemisphere, its candela from its cosine-weighted lumens.
fn rect(
    c: &Component<'_>,
    value: f64,
    units: &str,
    range: f64,
    cx: &mut Cx<'_>,
) -> (IxLightKind, IxLightIntensity) {
    let width = c.props.f64("source_width").unwrap_or(0.0);
    let height = c.props.f64("source_height").unwrap_or(0.0);
    c.props.consume(&["barn_door_angle", "barn_door_length"]);
    cx.report.add(
        Severity::Approximated,
        ReportCategory::Light,
        &c.at,
        "rect_light",
        format!("a {width} × {height} rect light is a spot light over its hemisphere; its area and barn doors are lost"),
    );
    let intensity = candela(value, units, PI, c, cx);
    let kind = IxLightKind::Spot {
        range,
        inner_angle: 0.0,
        outer_angle: PI / 2.0,
    };
    (kind, intensity)
}

fn light_extras(c: &Component<'_>, cx: &mut Cx<'_>) {
    let at = |k: &str| c.at.with(k);
    let use_temperature = c.props.bool("use_temperature") == Some(true);
    let temperature = c.props.f64("temperature");
    if use_temperature {
        cx.report.add(
            Severity::Approximated,
            ReportCategory::Light,
            &at("temperature"),
            "temperature",
            format!(
                "the colour temperature {temperature:?} K is not applied; the light colour is used"
            ),
        );
    }
    if c.props.bool("affects_world") == Some(false) {
        cx.report.add(
            Severity::Approximated,
            ReportCategory::Light,
            &at("affects_world"),
            "affects_world",
            "the light doesn't affect the world in Unreal; it imports lit",
        );
    }
}

fn local_light_extras(c: &Component<'_>, cx: &mut Cx<'_>) {
    if c.props.bool("use_inverse_squared_falloff") == Some(false) {
        cx.report.add(
            Severity::Approximated,
            ReportCategory::Light,
            &c.at.with("use_inverse_squared_falloff"),
            "falloff",
            "exponent falloff is drawn as the engine's inverse-square falloff",
        );
    }
    c.props.consume(&["light_falloff_exponent"]);
    let size: f64 = ["source_radius", "soft_source_radius", "source_length"]
        .iter()
        .filter_map(|k| c.props.f64(k))
        .sum();
    if size > 0.0 {
        cx.report.add(
            Severity::Approximated,
            ReportCategory::Light,
            &c.at.with("source_radius"),
            "source_size",
            "the light's source size is not carried; it is a point source",
        );
    }
}

fn camera(c: &Component<'_>, cx: &mut Cx<'_>, out: &mut Out) {
    let aspect = c
        .props
        .f64("aspect_ratio")
        .filter(|a| *a > 0.0)
        .unwrap_or(16.0 / 9.0);
    c.props.consume(&["constrain_aspect_ratio"]);
    let post = cine_lens(c, crate::post::camera_post(&c.props, &c.at, cx));
    let projection = match c.props.str("projection_mode") {
        Some("ORTHOGRAPHIC") => IxProjection::Orthographic {
            height: c.props.f64("ortho_width").unwrap_or(512.0) / aspect,
            near: NEAR_CM,
            far: FAR_CM,
        },
        _ => {
            let fov_y = match (
                c.class,
                c.props.f64("filmback_sensor_height"),
                c.props.f64("current_focal_length"),
            ) {
                ("CineCameraComponent", Some(h), Some(f)) if h > 0.0 && f > 0.0 => {
                    c.props.consume(&["field_of_view"]);
                    2.0 * (h / (2.0 * f)).atan()
                }
                _ => {
                    let h = c.props.f64("field_of_view").unwrap_or(90.0).to_radians();
                    2.0 * ((h / 2.0).tan() / aspect).atan()
                }
            };
            c.props.consume(&["ortho_width"]);
            IxProjection::Perspective {
                fov_y,
                near: NEAR_CM,
                far: FAR_CM,
            }
        }
    };
    cx.report.add(
        Severity::Info,
        ReportCategory::Camera,
        &c.at,
        "far_plane",
        format!(
            "Unreal's far plane is infinite; {FAR_CM} cm is used, with its {NEAR_CM} cm near plane"
        ),
    );
    out.components.push(IxComponent::Camera(IxCamera {
        projection,
        priority: 0,
        post,
    }));
}

/// A cine camera's lens (aperture, manual focus, filmback) over its post settings, as Unreal's
/// cine camera writes them into its own.
fn cine_lens(c: &Component<'_>, post: Option<IxPost>) -> Option<IxPost> {
    if c.class != "CineCameraComponent" {
        return post;
    }
    let lens = [
        c.props.f64("current_aperture"),
        c.props.f64("focus_settings_manual_focus_distance"),
        c.props.f64("filmback_sensor_width"),
        c.props.f64("filmback_sensor_height"),
    ];
    if lens.iter().all(Option::is_none) {
        return post;
    }
    let mut post = post.unwrap_or_default();
    let d = &mut post.depth_of_field;
    let [aperture, focus, width, height] = lens.map(|v| v.filter(|v| *v > 0.0));
    d.aperture = aperture.or(d.aperture);
    if let (Some(a), Some(camera)) = (aperture, post.exposure.camera.as_mut()) {
        // The lens's f-stop is the settings' fstop, which physical exposure uses.
        camera.aperture = a;
    }
    d.focus_distance = focus.or(d.focus_distance);
    d.sensor_width = width.or(d.sensor_width);
    d.sensor_height = height.or(d.sensor_height);
    Some(post)
}

fn audio(c: &Component<'_>, cx: &mut Cx<'_>, out: &mut Out) {
    let at = c.at.with("sound");
    let clip = match c.props.str("sound") {
        None => None,
        Some(sound) => match engine_ref::engine_path(sound) {
            Some(p) => {
                cx.report.add(
                    Severity::Dropped,
                    ReportCategory::Asset,
                    &at,
                    "engine_ref",
                    format!("{p} is engine content; the source plays nothing"),
                );
                None
            }
            None => {
                let id = format!("unreal:{sound}");
                let is_audio = cx
                    .assets
                    .get(&id)
                    .is_some_and(|(_, k)| *k == concordia_interchange::IxAssetKind::Audio);
                match (is_audio, cx.bundle.skipped(sound)) {
                    (true, _) => Some(IxId::new(id)),
                    (false, Some(why))
                        if why.contains("SoundCue") || sound.contains("SoundCue") =>
                    {
                        cx.report.add(
                            Severity::NeedsAgent,
                            ReportCategory::Component,
                            &at,
                            "sound_cue",
                            format!("{sound} is a sound cue ({why}); cues are graphs the engine doesn't import, so the source has no clip: pick a wave or write a .cue.ron"),
                        );
                        None
                    }
                    (false, why) => {
                        cx.report.add(
                            Severity::Dropped,
                            ReportCategory::Asset,
                            &at,
                            "sound",
                            format!(
                                "{sound} is not a sound wave in the bundle ({})",
                                why.unwrap_or("not exported")
                            ),
                        );
                        None
                    }
                }
            }
        },
    };
    let spatial = c.props.bool("override_attenuation") == Some(true)
        || c.props.get("attenuation_settings").is_some();
    out.components.push(IxComponent::AudioSource {
        clip,
        volume: c.props.f64("volume_multiplier").unwrap_or(1.0) as f32,
        looping: false,
        spatial,
        autoplay: c.props.bool("auto_activate").unwrap_or(true), // Unreal audio components auto-activate.
        bus: None,
        pitch: c.props.f64("pitch_multiplier").unwrap_or(1.0) as f32,
        min_distance: None,
        max_distance: None,
        max_instances: None,
    });
}
