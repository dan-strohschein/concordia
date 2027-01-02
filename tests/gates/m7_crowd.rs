//! M7 gate (7.9): a crowd of 100,000 made and run over MCP, on `examples/m7-crowd`'s square.
//!
//! - Item 1: an agent writes a pedestrian's template, spawns 100,000 of them and steps.
//! - Item 2: world hashes at ticks 1, 100 and 1,000 are the same at 1 and 8 threads and run to run.
//! - The animated crowd walks, and its animation with it.
//! - Item 4: walkers past the simulation LOD's distances tick at their reduced rate, and drawing
//!   the crowd near and far leaves the world's hash alone.
//!
//! Item 3 (60 Hz) is measured in release: `m7_crowd_perf`.

use concordia_testkit::gpu_required;
use serde_json::{Value, json};

use crate::m2_lamplight::lamplight::Town;

/// Walkers in the big crowd.
pub(crate) const CROWD: u64 = 100_000;

/// What the gate's agent writes: 100 pedestrians share one mind, and far ones tick less often.
const PEDESTRIAN: &str = r#"Template(
    format: 1,
    description: "A pedestrian, written by the gate's agent.",
    traits: {
        "Crowd": (
            agent: (max_speed: 1.4, radius: 0.25, height: 1.8, target_desired_distance: 0.5),
            crowd: (),
            mind: Some((template: "mind", group_size: 100)),
        ),
    },
    components: {
        "Name": "Pedestrian",
        "LodProfile": (distances: (20.0, 60.0, 120.0), rates: (2, 4, 8), hysteresis: 2.0),
    },
)
"#;

/// A copy of the example with the agent's template in it.
pub(crate) fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    concordia_tests::copy_example("m7-crowd", dir.path()).unwrap();
    let templates = dir.path().join("templates");
    std::fs::write(templates.join("pedestrian.template.ron"), PEDESTRIAN).unwrap();
    dir
}

/// The square with a spawner of `count` of `template`, on a server with `threads`.
pub(crate) async fn square(
    dir: &tempfile::TempDir,
    threads: usize,
    (template, count): (&str, u64),
) -> Town {
    let town = Town::connect(dir.path(), threads).await;
    // The walkers' meshes aren't in git.
    town.ok("gen_restore", json!({})).await;
    town.ok("scene_open", json!({"path": "scenes/square.scene.ron"}))
        .await;
    town.ok(
        "entity_spawn",
        json!({"components": {
            "Name": "Pedestrians",
            "Transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0],
                          "scale": [1.0, 1.0, 1.0]},
            "Spawner": {"template": template, "count": count, "seed": 11,
                        "distribution": {"Grid": {"spacing": 1.5}}},
        }}),
    )
    .await;
    town
}

#[tokio::test(flavor = "multi_thread")]
async fn m7_an_agent_makes_a_crowd_of_a_hundred_thousand() {
    let dir = project();
    let mut town = square(&dir, 8, ("pedestrian", CROWD)).await;
    let listed = town.ok("entity_templates", json!({})).await;
    let made = listed["templates"].as_array().unwrap();
    let made = made.iter().find(|t| t["name"] == "pedestrian").unwrap();
    assert_eq!(made["problem"], Value::Null, "{made}");
    let first = town.step(5).await;
    assert_ne!(town.step(60).await, first, "the world goes on");
    let walking = speeds(&town).await.iter().filter(|s| **s > 0.5).count();
    assert!(walking > 900, "{walking} of 1,000 walk");
    let stats = town.ok("terra_stats", json!({"world": "play"})).await;
    assert!(stats["entities"].as_u64().unwrap() > CROWD, "{stats}");
    // One mind to 100, and nothing else thinks.
    let minds = town.all("ai.Brain", "play").await;
    assert_eq!(minds.len() as u64, CROWD / 100);
    let groups = town.all("CrowdGroup", "play").await;
    let members = |c: &Value| c["CrowdGroup"]["members"].as_u64().unwrap();
    let total: u64 = groups.iter().map(|(_, c)| members(c)).sum();
    assert_eq!(total, CROWD, "everyone is in a group");
}

/// How fast 1,000 of the crowd go, in meters per second.
async fn speeds(town: &Town) -> Vec<f64> {
    let query =
        json!({"with": ["CrowdState"], "select": ["CrowdState"], "world": "play", "limit": 1000});
    let found = town.ok("query_run", query).await;
    let speed = |row: &Value| {
        let v = row["components"]["CrowdState"]["velocity"]
            .as_array()
            .unwrap();
        v.iter()
            .map(|x| x.as_f64().unwrap().powi(2))
            .sum::<f64>()
            .sqrt()
    };
    found["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(speed)
        .collect()
}

/// The animated crowd (M7): nobody like them stands in the scene, and they stride as they walk.
#[tokio::test(flavor = "multi_thread")]
async fn m7_strollers_walk_and_their_graphs_follow() {
    let dir = project();
    let mut town = Town::connect(dir.path(), 8).await;
    town.ok("gen_restore", json!({})).await;
    town.ok("scene_open", json!({"path": "scenes/strollers.scene.ron"}))
        .await;
    town.step(120).await;
    let walking = speeds(&town).await.iter().filter(|s| **s > 0.3).count();
    assert!(walking > 800, "{walking} of 1,000 walk");
    let query = json!({"with": ["MoveSpeed"], "select": ["AnimGraphPlayer", "Pose"], "world": "play", "limit": 1000});
    let found = town.ok("query_run", query).await;
    let rows = found["rows"].as_array().unwrap();
    let striding = rows.iter().filter(|r| {
        r["components"]["AnimGraphPlayer"]["floats"]["walk_amount"].as_f64() > Some(0.3)
    });
    let striding = striding.count();
    assert!(striding > 800, "{striding} of 1,000 stride");
    for row in rows {
        let bones = row["components"]["Pose"]["bones"].as_array();
        assert_eq!(bones.map(Vec::len), Some(22), "a posed mannequin");
    }
}

/// The hashes at ticks 1, 100 and 1,000 of `count` pedestrians.
async fn hashes(threads: usize, count: u64) -> Vec<String> {
    let dir = project();
    let mut town = square(&dir, threads, ("pedestrian", count)).await;
    let mut out = Vec::new();
    for ticks in [1, 99, 900] {
        out.push(town.step(ticks).await);
    }
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn m7_crowd_hashes_match_across_threads_and_runs() {
    // Three servers at once: one after another they take two minutes.
    let (one, eight, again) = tokio::join!(hashes(1, 10_000), hashes(8, 10_000), hashes(8, 10_000));
    assert_eq!(one, eight, "1 and 8 threads");
    assert_eq!(eight, again, "run to run");
}

/// The `SimLod` of the walker in `row`.
fn lod(row: &(String, Value)) -> (u64, bool) {
    let lod = &row.1["SimLod"];
    (
        lod["level"].as_u64().unwrap(),
        lod["due"].as_bool().unwrap(),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn m7_far_walkers_tick_at_their_reduced_rate() {
    // The viewer is at z = 150 and 900 walkers fill ±22 m round the middle: all between 120 and
    // 180 m away, so at level 3, due once in 8 ticks.
    let dir = project();
    let mut town = square(&dir, 4, ("pedestrian", 900)).await;
    town.step(5).await;
    let mut due = [0u32; 4];
    let mut count = [0u32; 4];
    for _ in 0..8 {
        town.step(1).await;
        for row in town.all("SimLod", "play").await {
            let (level, is_due) = lod(&row);
            count[level as usize] += 1;
            due[level as usize] += u32::from(is_due);
        }
    }
    assert_eq!(count, [0, 0, 0, 900 * 8], "everyone is far");
    assert_eq!(due[3], 900, "each once in 8 ticks");
}

#[tokio::test(flavor = "multi_thread")]
async fn m7_drawing_the_crowd_near_and_far_leaves_its_hash_alone() {
    // The walker's template draws its near mesh within 30 m and the far one beyond.
    let (a, b) = (project(), project());
    let mut drawn = square(&a, 4, ("walker", 900)).await;
    let mut plain = square(&b, 4, ("walker", 900)).await;
    for z in [150.0, 25.0, 60.0] {
        let view = json!({"eye": [0.0, 9.0, z], "target": [0.0, 0.0, 0.0],
            "projection": {"Perspective": {"far": 1000.0, "fov_y": 0.87, "near": 0.1}}});
        let args = json!({"view": view, "width": 320, "height": 180, "world": "play"});
        let (a, b) = (drawn.step(20).await, plain.step(20).await);
        assert_eq!(a, b);
        if let Err(e) = drawn.call("capture_screenshot", args).await {
            assert!(
                e.text.contains("GpuUnavailable") && !gpu_required(),
                "{}",
                e.text
            );
        }
    }
    assert_eq!(drawn.step(20).await, plain.step(20).await);
}
