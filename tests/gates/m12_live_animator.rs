//! M12 live gate (`just gate-live M12`, R14): outcome checks for a real Claude Code session in
//! which the animator keys "a two-second loopable wave on the mannequin's right arm; the hand
//! never passes through the head". Asserts outcomes, never transcripts: the clip validates, its
//! first and last frames give the same pose, `rig.evaluate` at every frame keeps the hand outside
//! the head's capsule, and the edits are journaled with the agent's actor.
//!
//! Reads the agent's project (`M12_LIVE_PROJECT`), the `claude -p --output-format json` result
//! (`M12_LIVE_RESULT`) and the names of the variables in the agent's environment
//! (`M12_LIVE_ENV`). Written at 12.0a as a shell; 12.14 adds the animator's scope, the runner
//! script (`tools/gates/m12_live.sh`) and its prompt, and fills in the outcome checks. Never run
//! by an agent: it spends subscription usage.

use std::path::PathBuf;

use serde_json::Value;

fn env_path(var: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("set {var} (run via `just gate-live M12`)"))
}

fn read(var: &str) -> String {
    let path = env_path(var);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
#[ignore = "run via just gate-live M12"]
fn m12_live_animator_keys_a_wave() {
    let result: Value = serde_json::from_str(&read("M12_LIVE_RESULT")).unwrap();
    assert_eq!(result["is_error"], false, "the agent run failed: {result}");
    for name in read("M12_LIVE_ENV").lines() {
        assert!(
            !name.ends_with("_API_KEY") && !name.ends_with("_AUTH_TOKEN"),
            "the agent's environment had {name}"
        );
    }
    let project = env_path("M12_LIVE_PROJECT");
    let clips: Vec<PathBuf> = std::fs::read_dir(project.join("clips"))
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    assert!(
        clips
            .iter()
            .any(|p| p.to_string_lossy().ends_with(".clip.ron")),
        "the animator left no clips/*.clip.ron in {} (the clip format is 12.10a's, the \
         animator's tools 12.14's)",
        project.display()
    );
    panic!(
        "the outcome checks (validation, loop, hand outside the head at every frame, journal \
         actor) need rig.evaluate and anim.key_*; 12.14 writes them"
    );
}
