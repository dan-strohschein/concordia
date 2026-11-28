//! The conformance suite on the native backend's dylib path, against the conformance module
//! built as a library (`just native-fixtures`).

use std::sync::Arc;

use concordia_script::{ModuleSource, ScriptBackend, ScriptModule};
use concordia_script_native::NativeBackend;

fn load() -> Arc<dyn ScriptModule> {
    let path =
        concordia_tests::native_fixture_path("conformance_guest").unwrap_or_else(|e| panic!("{e}"));
    NativeBackend::new(copy_dir())
        .load(&ModuleSource::File(path))
        .expect("the conformance library loads")
}

concordia_script::conformance_suite!(load);

/// Where the backend copies libraries before loading them: this build's own scratch folder. A fixed
/// folder in `/tmp` is owned by whoever ran the tests first, and another user then can't write to
/// it (M8 8.12d: the real-GPU runner's account, after the author's).
fn copy_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("concordia-native-tests")
}
