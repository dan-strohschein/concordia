//! The conformance suite on the V2 table (M6 6.3): the conformance module built with both
//! tables (`just native-fixtures`), run through `concordia_module_v2`, at 1 and 8 threads.

use std::sync::Arc;

use concordia_script::{ModuleSource, ScriptBackend, ScriptModule};
use concordia_script_native::NativeBackend;

fn load() -> Arc<dyn ScriptModule> {
    let path = concordia_tests::native_fixture_path("conformance_guest_abi2")
        .unwrap_or_else(|e| panic!("{e}"));
    NativeBackend::new(copy_dir())
        .load(&ModuleSource::File(path))
        .expect("the conformance library loads")
}

concordia_script::conformance_suite!(load);

/// This build's own scratch folder for the copies the backend loads.
fn copy_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("concordia-native-tests-v2")
}
