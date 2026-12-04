//! M5 gate item 2 (`just gate-tests M5`, the plan's "Milestone gate (amended)"): the Godot sample
//! (`examples/godot-sample`) imported through `import.run` as `agent:gate`.
//!
//! 1. One undoable transaction: the import is one commit by the gate's agent, undo removes every
//!    file it wrote and redo writes them back byte for byte.
//! 2. Reproducible: a second import writes nothing and every file is byte-identical (the private
//!    port gate's verdict, `port_gate::judge::import`).
//! 3. The report and provenance it writes match their snapshots.
//! 4. World bounds: every node within 1 mm of the Godot 4.7.2 oracle (5.4's check,
//!    `godot_import::assert_world_bounds_match_oracle`).

use crate::import_gate::{GODOT, ImportGate};

#[test]
fn m5_godot_import_is_one_undoable_reproducible_transaction_with_snapshots() {
    let mut gate = ImportGate::new(GODOT);
    let written = gate.assert_one_undoable_reproducible_import();
    for file in [
        "scenes/grove.scene.ron",
        "import-report.ron",
        "import-provenance.ron",
    ] {
        let path = format!("{}/{file}", GODOT.dest);
        assert!(written.contains_key(&path), "{path}: {:?}", written.keys());
    }
    insta::assert_snapshot!(
        "m5_godot_import_report",
        gate.read_written("import-report.ron")
    );
    insta::assert_snapshot!(
        "m5_godot_import_provenance",
        gate.read_written("import-provenance.ron")
    );
}

#[test]
fn m5_godot_import_world_bounds_within_1mm_of_godot_oracle() {
    crate::godot_import::assert_world_bounds_match_oracle();
}
