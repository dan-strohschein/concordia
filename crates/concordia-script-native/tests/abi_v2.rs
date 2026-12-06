//! The V2 table (M6 6.3): hosts prefer `concordia_module_v2` and fall back to V1, so V1 script
//! modules load unchanged; V2 adds method calls with host callbacks.

use std::path::PathBuf;

use concordia_script::conformance::Rig;
use concordia_script::{ModuleSource, ScriptBackend, ScriptModule};
use concordia_script_native::{CallError, CallHost, NativeBackend};
use serde_json::{Value, json};

fn fixture(name: &str) -> PathBuf {
    concordia_tests::native_fixture_path(name).unwrap_or_else(|e| panic!("{e}"))
}

fn backend() -> (NativeBackend, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    (NativeBackend::new(dir.path()), dir)
}

/// Records callbacks; never reached by modules without methods.
#[derive(Default)]
struct NoHost {
    calls: usize,
}

impl CallHost for NoHost {
    fn invoke(&mut self, _: &str, _: &[u8]) -> Result<Vec<u8>, Vec<u8>> {
        self.calls += 1;
        Err(b"{}".to_vec())
    }

    fn log(&mut self, _: &str) {
        self.calls += 1;
    }
}

#[test]
fn v1_script_modules_still_load() {
    let (backend, _dir) = backend();
    let module = backend.load_library(&fixture("conformance_guest")).unwrap();
    assert_eq!(module.table_version(), 1, "a V1 library is read through V1");
    let desc = module.describe().unwrap();
    assert_eq!(desc.name, "conformance");
    let err = module.call("conf.anything", b"{}", &mut NoHost::default());
    assert!(matches!(err, Err(CallError::NoCall)), "{err:?}");
    let mut rig = Rig::with_host(module, 1, &[], |_| {});
    let id = rig.spawn(&[
        ("conf.Position", json!({"x": 0.0, "y": 0.0})),
        ("conf.Velocity", json!({"x": 1.0, "y": 0.0})),
    ]);
    rig.step(1);
    assert!(rig.get(id, "conf.Position").unwrap()["x"].as_f64().unwrap() > 0.0);
}

#[test]
fn v2_table_is_preferred_and_describes_through_its_module_key() {
    let (backend, _dir) = backend();
    // This build exports both tables (V1 from `export_module!`, V2 beside it).
    let module = backend
        .load_library(&fixture("conformance_guest_abi2"))
        .unwrap();
    assert_eq!(module.table_version(), 2, "V2 is preferred over V1");
    let raw: Value = serde_json::from_slice(&module.describe_json().unwrap()).unwrap();
    assert_eq!(raw["module"]["name"], "conformance");
    assert_eq!(module.describe().unwrap().name, "conformance");
    let mut host = NoHost::default();
    let err = module.call("conf.nothing", b"{}", &mut host).unwrap_err();
    let CallError::Guest(json) = err else {
        panic!("expected the guest's error, got {err:?}");
    };
    let json: Value = serde_json::from_slice(&json).unwrap();
    assert_eq!(json["kind"], "method_not_found", "{json}");
    assert_eq!(host.calls, 0);
    let any = backend.load(&ModuleSource::File(fixture("conformance_guest_abi2")));
    assert!(any.is_ok());
}
