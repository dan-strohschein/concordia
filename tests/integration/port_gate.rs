//! The private port gate's tracked half (M5 5.9, D14): without the port it fails with the fix,
//! never passing vacuously. The gate itself is `tests/gates/port_m5.rs` (`just gate-port M5`).

use concordia_tests::port_gate::{self, PortGateError};

#[tokio::test]
async fn port_gate_fails_without_env() {
    let err = port_gate::run(|_| None)
        .await
        .expect_err("the private gate must fail without CONCORDIA_PORT_SRC/PROJECT");
    assert!(
        matches!(&err, PortGateError::Unset { vars } if vars.len() == 2),
        "{err}"
    );
    let text = err.to_string();
    for needle in [
        "CONCORDIA_PORT_SRC",
        "CONCORDIA_PORT_PROJECT",
        "port/gate.ron",
        "porting-from-godot.md",
        "never skips",
    ] {
        assert!(text.contains(needle), "{needle:?} missing from: {text}");
    }
}

#[tokio::test]
async fn port_gate_fails_on_a_port_without_a_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let (src, project) = (dir.path().join("src"), dir.path().join("project"));
    std::fs::create_dir_all(&src).unwrap();
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(src.join("project.godot"), "config_version=5\n").unwrap();
    std::fs::write(project.join("concordia.toml"), "").unwrap();
    let vars = [
        ("CONCORDIA_PORT_SRC", src.into_os_string()),
        ("CONCORDIA_PORT_PROJECT", project.into_os_string()),
    ];
    let lookup = |name: &str| {
        vars.iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| v.clone())
    };
    let err = port_gate::run(lookup).await.unwrap_err();
    assert!(
        matches!(
            err,
            PortGateError::Missing {
                file: "port/gate.ron",
                ..
            }
        ),
        "{err}"
    );
}
