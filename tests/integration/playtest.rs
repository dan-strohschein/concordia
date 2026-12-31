//! Multi-client play-tests (M22 22.3d): an agent plays the co-op sample with two client processes
//! over MCP, as the editor does with windows.

use std::path::Path;
use std::time::{Duration, Instant};

use concordia_tests::bins::concordia_bin;
use concordia_tests::mcp_client::McpClient;
use serde_json::{Value, json};

use crate::coop::copy_sample;
use crate::test_room::{at, flat};

/// The longest anything here may take (clients load the project first).
const PATIENCE: Duration = Duration::from_secs(60);

struct Agent(McpClient);

impl Agent {
    async fn on(project: &Path) -> Self {
        let args = ["mcp", "--project", project.to_str().unwrap()];
        Self(McpClient::spawn(&concordia_bin(), &args).await.unwrap())
    }

    async fn ok(&self, tool: &str, params: Value) -> Value {
        let answer = self.0.call(tool, params).await;
        answer.unwrap_or_else(|e| panic!("{tool}: {e:?}"))
    }

    async fn refused(&self, tool: &str, params: Value) -> String {
        let answer = self.0.call(tool, params).await;
        format!("{:?}", answer.expect_err(tool))
    }

    /// `method`'s result in client `client`.
    async fn in_client(&self, client: u16, method: &str, params: Value) -> Value {
        let call = json!({"client": client, "method": method, "params": params});
        self.ok("net_playtest_call", call).await["result"].clone()
    }

    /// Where player `player` is on client `client`'s screen.
    async fn seen(&self, client: u16, player: &Value) -> Option<[f64; 3]> {
        let query = json!({"with": ["coop.Fighter"], "world": "play"});
        let rows = self.in_client(client, "query.run", query).await["rows"].clone();
        let rows = rows.as_array().unwrap();
        let theirs = |r: &&Value| r["components"]["NetOwner"]["player"] == *player;
        rows.iter().find(theirs).map(|r| at(&r["components"]))
    }

    /// The play-test's status once `done`.
    async fn until(&self, what: &str, done: impl Fn(&Value) -> bool) -> Value {
        let start = Instant::now();
        loop {
            let status = self.ok("net_playtest_status", json!({})).await;
            if done(&status) {
                return status;
            }
            assert!(start.elapsed() < PATIENCE, "{what}: {status}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

fn key(key: &str, pressed: bool) -> Value {
    json!({"events": [{"event": {"Key": {"key": key, "pressed": pressed}}}]})
}

/// Each running client keeps a folder of its own while it lives.
fn running(project: &Path) -> usize {
    std::fs::read_dir(project.join(".concordia/net")).map_or(0, |dir| {
        let names = dir.map(|e| e.unwrap().file_name().into_string().unwrap());
        names.filter(|n| n.starts_with("run-")).count()
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_plays_two_clients_and_each_sees_the_other() {
    let dir = tempfile::tempdir().unwrap();
    copy_sample(dir.path());
    let agent = Agent::on(dir.path()).await;
    let scene = json!({"path": "scenes/arena.scene.ron"});
    agent.ok("scene_open", scene).await;
    let idle = agent.ok("net_playtest_status", json!({})).await;
    assert_eq!(idle["clients"], json!([]));
    // An edit that isn't saved: clients play the scene as it is in the editor.
    let flag = json!({"components": {"Name": "Flag"}});
    agent.ok("entity_spawn", flag).await;

    let start = json!({"clients": 2, "latency_ms": 20, "windows": false});
    let started = agent.ok("net_playtest_start", start).await;
    assert_eq!(started["clients"].as_array().unwrap().len(), 2, "{started}");
    let joined = |s: &Value| {
        let clients = s["clients"].as_array().unwrap();
        clients.iter().all(|c| c["state"] == "joined")
    };
    let status = agent.until("both join", joined).await;
    let [one, two] = [0, 1].map(|i| status["clients"][i]["player"].clone());
    assert_ne!(one, two);
    assert_eq!(running(dir.path()), 2);

    for client in [1, 2] {
        let query = json!({"with": ["Name"], "world": "play", "limit": 1000});
        let named = agent.in_client(client, "query.run", query).await;
        assert!(
            named.to_string().contains("\"Flag\""),
            "client {client}: {named}"
        );
    }

    // Player one walks; player two's screen shows it.
    let before = agent.seen(2, &one).await.unwrap();
    agent.in_client(1, "input.inject", key("D", true)).await;
    let start = Instant::now();
    let walked = loop {
        let now = agent
            .seen(2, &one)
            .await
            .map_or(0.0, |now| flat(before, now));
        if now > 1.0 || start.elapsed() > PATIENCE {
            break now;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    agent.in_client(1, "input.inject", key("D", false)).await;
    assert!(walked > 1.0, "client 2 saw player one walk {walked} m");

    // One client's connection gets worse; the other's stays.
    let link = json!({"client": 2, "latency_ms": 120, "loss": 0.05});
    agent.ok("net_playtest_link", link).await;
    let start = Instant::now();
    let simulated = |stats: Value| stats["connection"]["simulated"].clone();
    let worse = json!({"latency_ms": 120, "jitter_ms": 0, "loss": 0.05});
    while simulated(agent.in_client(2, "net.stats", json!({})).await) != worse {
        assert!(start.elapsed() < PATIENCE, "the link never changed");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let other = simulated(agent.in_client(1, "net.stats", json!({})).await);
    assert_eq!(other["latency_ms"], 20);
    let server = agent.ok("net_stats", json!({})).await;
    assert_eq!(server["players"].as_array().unwrap().len(), 2, "{server}");

    // What a client must not be asked.
    // `scene.save` and `sim.stop` count as neither mutating nor pure.
    for method in ["entity.spawn", "scene.save", "sim.stop", "session.open"] {
        let call = json!({"client": 1, "method": method});
        let why = agent.refused("net_playtest_call", call).await;
        let refusal = format!("{method} doesn't work in a play-test client");
        assert!(why.contains(&refusal), "{why}");
    }
    let mut human = key("D", true);
    human["actor"] = json!("human:local");
    let posing = json!({"client": 1, "method": "input.inject", "params": human});
    let why = agent.refused("net_playtest_call", posing).await;
    assert!(why.contains("acts as you"), "{why}");
    let nobody = agent
        .refused("net_playtest_link", json!({"client": 3}))
        .await;
    assert!(nobody.contains("no client 3"), "{nobody}");

    // Stopping play by any way ends the clients, and nothing stays behind.
    agent.ok("sim_stop", json!({})).await;
    let stopped = agent.ok("net_playtest_status", json!({})).await;
    assert_eq!(
        (&stopped["address"], &stopped["clients"]),
        (&Value::Null, &json!([]))
    );
    let start = Instant::now();
    while running(dir.path()) > 0 {
        assert!(start.elapsed() < Duration::from_secs(10), "clients stayed");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let again = agent.refused("net_playtest_stop", json!({})).await;
    assert!(again.contains("no play-test is running"), "{again}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_play_test_that_cannot_start_says_why_and_leaves_play_alone() {
    let dir = tempfile::tempdir().unwrap();
    copy_sample(dir.path());
    let agent = Agent::on(dir.path()).await;
    let start = |clients: u16| json!({"clients": clients, "windows": false});
    for count in [0, 5] {
        let why = agent.refused("net_playtest_start", start(count)).await;
        assert!(why.contains("1 to 4"), "{why}");
    }
    let mut lossy = start(1);
    lossy["loss"] = json!(1.5);
    let why = agent.refused("net_playtest_start", lossy).await;
    assert!(why.contains("loss must be 0–1"), "{why}");
    drop(agent);

    let toml = dir.path().join("concordia.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let (before, _) = text.split_once("# `concordia run --server`").unwrap();
    std::fs::write(&toml, before).unwrap();
    let agent = Agent::on(dir.path()).await;
    let tools = agent.0.tools().await;
    assert!(
        !tools.iter().any(|t| t.name.starts_with("net_playtest")),
        "a project without [net] has no use for them"
    );
}
