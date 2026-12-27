//! The play-time shader inventory (M19 19.2): one list for the cook, every request keyed.

use std::collections::BTreeSet;

use concordia_render::ClosureBudget;
use concordia_shaders::Target;

/// Both targets list the renderer's fixed requests and cloth's four kernels, each once, every one
/// with a path-free key under the runtime's roots.
#[test]
fn the_inventory_lists_every_play_time_module_for_both_targets() {
    let ddc = tempfile::tempdir().unwrap();
    let roots = concordia_runtime::shader_roots(ddc.path()).unwrap();
    let budget = ClosureBudget::new(ClosureBudget::MAX).unwrap();
    for target in [Target::Msl, Target::SpirV] {
        let list =
            concordia_runtime::shader_requests(target, ddc.path(), budget, (&[], &[])).unwrap();
        let keys: BTreeSet<_> = list.iter().map(|r| roots.key(r).unwrap()).collect();
        assert_eq!(keys.len(), list.len());
        let cloth = keys
            .iter()
            .filter(|k| k.file == "cloth:cloth.slang")
            .count();
        assert_eq!(cloth, 4, "the solver's kernels");
        assert!(
            keys.iter()
                .any(|k| k.file == "render:forward.slang" && k.entry == "fs")
        );
        println!("{target:?}: {} requests", list.len());
    }
}
