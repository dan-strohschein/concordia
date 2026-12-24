//! Navigation: regions become build volumes (rebuilt by Recast, D9) with a cost area, agents
//! become `NavAgent`s on the body they move, obstacles that carve become blocked areas, and what
//! `concordia-nav` lacks (links, avoidance) is reported.

use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;
use concordia_nav::{NavAgent, NavArea, NavAreaKind, NavMeshVolume};

use crate::engine::*;
use crate::support::*;

const NAV: &str = r#"[gd_scene format=3]

[sub_resource type="NavigationMesh" id="NavigationMesh_1"]
vertices = PackedVector3Array(-4, 0, -2, 6, 0, -2, 6, 0.5, 4, -4, 0, 4)
polygons = [PackedInt32Array(3, 2, 1, 0)]
agent_radius = 0.4
agent_height = 1.6
agent_max_climb = 0.3
agent_max_slope = 40.0
cell_size = 0.2
cell_height = 0.1
edge_max_error = 1.0
region_min_size = 4.0

[sub_resource type="NavigationMesh" id="NavigationMesh_2"]
agent_radius = 0.4

[node name="Level" type="Node3D"]

[node name="Navigation" type="NavigationRegion3D" parent="."]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 1, 0, 1)
navigation_mesh = SubResource("NavigationMesh_1")
travel_cost = 2.0
enter_cost = 3.0

[node name="Defaults" type="NavigationRegion3D" parent="."]
navigation_mesh = SubResource("NavigationMesh_1")

[node name="Empty" type="NavigationRegion3D" parent="."]

[node name="Unbaked" type="NavigationRegion3D" parent="."]
navigation_mesh = SubResource("NavigationMesh_2")

[node name="Rock" type="NavigationObstacle3D" parent="."]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 3, 0, 0)
height = 2.0
vertices = PackedVector3Array(-1, 0, -0.5, 1, 0, -0.5, 1, 0, 0.5, -1, 0, 0.5)
affect_navigation_mesh = true

[node name="Puddle" type="NavigationObstacle3D" parent="."]
radius = 0.5
avoidance_enabled = true

[node name="Ladder" type="NavigationLink3D" parent="."]
end_position = Vector3(0, 3, 2)

[node name="Walker" type="CharacterBody3D" parent="."]

[node name="Agent" type="NavigationAgent3D" parent="Walker"]
target_position = Vector3(4, 0, -9)
radius = 0.4
height = 1.8
max_speed = 3.0
path_desired_distance = 0.5
target_desired_distance = 0.8
path_max_distance = 4.0
avoidance_enabled = true

[node name="Lone" type="NavigationAgent3D" parent="."]
"#;

fn nav_project() -> Project {
    let p = Project::new();
    p.write("scenes/nav.tscn", NAV);
    p
}

#[test]
fn nav_region_and_agent_map() {
    let p = nav_project();
    let doc = p.read();
    let level = scene(&doc, "scenes/nav.tscn");
    let entries = &doc.report.entries;

    // The region: a volume covering its navmesh about the node (the engine centres the box).
    let IxComponent::NavVolume(v) = component(node(level, "Navigation"), "NavVolume") else {
        unreachable!()
    };
    assert_eq!(v.half_extents, [6.0, 0.5 + 1.6, 4.0], "{v:?}");
    assert_eq!(
        (v.agent_radius, v.agent_height, v.agent_max_climb),
        (0.4, 1.6, 0.3)
    );
    assert_eq!(v.agent_max_slope_deg, 40.0);
    assert_eq!(
        (v.cell_size, v.cell_height, v.edge_max_error),
        (0.2, 0.1, 1.0)
    );
    assert_eq!(v.travel_cost, 2.0);
    // M21 21.100: baked, its polygons are the navmesh as they are (a static navmesh), so the
    // volume's box and a rebuild don't apply.
    let baked = v.baked.as_ref().expect("the baked polygons");
    assert_eq!(baked.vertices.len(), 4);
    assert_eq!(baked.vertices[2], [6.0, 0.5, 4.0]);
    assert_eq!(baked.polygons, vec![vec![3, 2, 1, 0]]);
    assert_reported(entries, "Navigation", "navigation_mesh", Severity::Info);
    let bounds = |at: &str| {
        entries
            .iter()
            .any(|e| e.feature == "navmesh_bounds" && e.source_ref.object.contains(at))
    };
    assert!(!bounds("Navigation"), "a baked region's box isn't reported");
    // Unbaked: Recast rebuilds it in the engine's default box, as before.
    let IxComponent::NavVolume(u) = component(node(level, "Unbaked"), "NavVolume") else {
        unreachable!()
    };
    assert_eq!(
        (u.baked.as_ref(), u.half_extents),
        (None, [50.0, 10.0, 50.0])
    );
    assert_reported(
        entries,
        "Unbaked",
        "navigation_mesh",
        Severity::Approximated,
    );
    assert_reported(entries, "Unbaked", "navmesh_bounds", Severity::Approximated);
    assert_reported(
        entries,
        "Navigation",
        "navigation_mesh/region_min_size",
        Severity::Dropped,
    );
    assert_reported(entries, "Navigation", "enter_cost", Severity::Dropped);
    // Godot's NavigationMesh defaults are written explicitly.
    let IxComponent::NavVolume(d) = component(node(level, "Defaults"), "NavVolume") else {
        unreachable!()
    };
    assert_eq!(d.travel_cost, 1.0);
    let empty = node(level, "Empty");
    assert!(!kinds(empty).contains(&"NavVolume"), "{:?}", kinds(empty));
    assert_reported(entries, "Empty", "navigation_mesh", Severity::Dropped);

    // Obstacles that carve the navmesh block their footprint; avoidance-only ones are reported.
    let IxComponent::NavArea(rock) = component(node(level, "Rock"), "NavArea") else {
        unreachable!()
    };
    assert_eq!(rock.half_extents, [1.0, 2.0, 0.5]);
    assert_eq!(rock.cost, None);
    assert!(!kinds(node(level, "Puddle")).contains(&"NavArea"));
    assert_reported(entries, "Puddle", "avoidance", Severity::Dropped);
    // Links have no engine equivalent: an entity with an Unknown component, reported.
    assert_eq!(kinds(node(level, "Ladder")), ["Unknown"]);

    // Agents go on the body they move; Godot's defaults are explicit.
    let walker = node(level, "Walker");
    let IxComponent::NavAgent(a) = component(walker, "NavAgent") else {
        unreachable!()
    };
    assert_eq!((a.radius, a.height, a.max_speed), (0.4, 1.8, 3.0), "{a:?}");
    assert_eq!(
        (
            a.path_desired_distance,
            a.target_desired_distance,
            a.path_max_distance
        ),
        (0.5, 0.8, 4.0)
    );
    assert_reported(
        entries,
        "Walker/Agent",
        "target_position",
        Severity::NeedsAgent,
    );
    // M21 21.111: Godot's avoidance only hands a script a safe velocity (velocity_computed);
    // read and reported as Info (the engine's CrowdAgent steers by itself, so it isn't added).
    assert_reported(entries, "Walker/Agent", "avoidance_enabled", Severity::Info);
    assert!(!kinds(walker).contains(&"CrowdAgent"));
    assert!(
        !entries
            .iter()
            .any(|e| e.message.contains("avoidance_enabled") && e.severity == Severity::Dropped),
        "avoidance_enabled is no longer an unknown property"
    );
    let IxComponent::NavAgent(lone) = component(node(level, "Lone"), "NavAgent") else {
        unreachable!()
    };
    assert_eq!(
        (lone.radius, lone.height, lone.max_speed),
        (0.5, 1.0, 10.0),
        "Godot's NavigationAgent3D defaults"
    );
    assert_eq!(
        (
            lone.path_desired_distance,
            lone.target_desired_distance,
            lone.path_max_distance
        ),
        (1.0, 1.0, 5.0)
    );

    // Lowered, the scene loads with the engine's navigation components.
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let s = read_scene(&plan, "nav");
    let region = entity(&s, "Navigation");
    let volume: NavMeshVolume = get(region, "NavMeshVolume");
    assert_eq!(volume.half_extents.to_array(), [6.0, 2.1, 4.0]);
    assert_eq!(
        (volume.agent_radius, volume.agent_height, volume.cell_size),
        (0.4, 1.6, 0.2)
    );
    assert_eq!(volume.agent_max_slope_deg, 40.0);
    assert_eq!(volume.baked.as_ref().map(|b| b.polygons.len()), Some(1));
    let cost: NavArea = get(region, "NavArea");
    assert_eq!(cost.kind, NavAreaKind::Cost { cost: 2.0 });
    assert_eq!(cost.half_extents, volume.half_extents);
    assert!(
        !has(entity(&s, "Defaults"), "NavArea"),
        "cost 1 needs no area"
    );
    let blocked: NavArea = get(entity(&s, "Rock"), "NavArea");
    assert_eq!(blocked.kind, NavAreaKind::Blocked);
    let agent: NavAgent = get(entity(&s, "Walker"), "NavAgent");
    assert_eq!(
        agent.target, None,
        "Godot agents move only when a script asks"
    );
    assert_eq!((agent.radius, agent.max_speed), (0.4, 3.0));
    agent.validate(entity(&s, "Walker").id).unwrap();
    assert!(!has(entity(&s, "Agent"), "NavAgent"));
}
