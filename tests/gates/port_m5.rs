//! M5's private gate (5.9, D14): M2 2.9's checks on the reference port's level 1 (reproducible
//! import, oracle suites at or above the Godot baseline, honest translation units, the
//! playthrough, the replay at 1 and N threads, goldens). It reads the port only through
//! `CONCORDIA_PORT_SRC`/`CONCORDIA_PORT_PROJECT` and its expectations from the port project's
//! `port/gate.ron`; run it with `just gate-port M5`. It is not part of `just gate-tests M5`.

use concordia_tests::port_gate;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the private reference port: `just gate-port M5` with CONCORDIA_PORT_SRC and CONCORDIA_PORT_PROJECT (fails, never skips)"]
async fn port_m5_private_gate() {
    let report = port_gate::run(|name| std::env::var_os(name))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    eprintln!("{report}");
    assert!(report.passed(), "the private gate failed:\n{report}");
}
