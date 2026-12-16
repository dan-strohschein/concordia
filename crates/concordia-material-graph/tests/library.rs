//! The material node library (ADR-0386): what `material.list_nodes` offers, and that each op's
//! Slang template names only its own inputs.

use concordia_material_graph::{material_library, ops};

#[test]
fn every_op_is_listed_once_with_docs_and_outputs() {
    let lib = material_library();
    assert_eq!(lib.nodes().count(), ops().len(), "op names are unique");
    for op in ops() {
        let def = lib.get(op.op).expect("listed");
        assert!(def.pure && def.exec_in.is_empty());
        assert!(!def.docs.is_empty() && !def.outputs.is_empty(), "{}", op.op);
        assert_eq!(op.op.split('.').count(), 2, "`<family>.<name>`: {}", op.op);
    }
    for family in [
        "input", "math", "vector", "color", "noise", "pattern", "texture", "normal", "uv", "view",
        "param", "constant", "instance", "light",
    ] {
        assert!(ops().iter().any(|o| o.family == family), "{family}");
    }
}

#[test]
fn slang_templates_name_only_the_ops_inputs() {
    for op in ops() {
        let mut rest = op.slang;
        while let Some(open) = rest.find('{') {
            let close = rest[open..].find('}').expect("closed") + open;
            let name = &rest[open + 1..close];
            assert!(
                name == "G" || name == "T" || op.input(name).is_some(),
                "{}: {{{name}}}",
                op.op
            );
            rest = &rest[close + 1..];
        }
        for input in &op.inputs {
            assert!(
                op.slang.contains(&format!("{{{}}}", input.name)),
                "{} ignores {}",
                op.op,
                input.name
            );
        }
    }
}

#[test]
fn the_json_has_typed_pins() {
    let json = material_library().to_json();
    let sample = &json["texture.sample"];
    assert_eq!(sample["inputs"][0]["name"], "texture");
    assert_eq!(sample["inputs"][0]["required"], true);
    assert_eq!(sample["outputs"][1]["name"], "rgb");
    assert_eq!(
        json["math.add"]["outputs"][0]["ty"], "Numeric",
        "generic pins as the script graph writes them"
    );
}
