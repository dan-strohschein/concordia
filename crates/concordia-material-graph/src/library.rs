//! The material node library in the script graph's JSON shape (`material.list_nodes`).

use concordia_graph::{GenericKind, NodeDef, NodeLibrary, PinDef, PinType};

use crate::ops;
use crate::spec::{Fallback, OpSpec, PinTy, Res, Sel};

/// Every material node, for the editor's palette and agents.
pub fn material_library() -> NodeLibrary {
    let mut lib = NodeLibrary::default();
    for op in ops::all() {
        lib.add(def_of(op));
    }
    lib
}

fn def_of(op: &OpSpec) -> NodeDef {
    NodeDef {
        op: op.op.to_owned(),
        category: op.family.to_owned(),
        docs: op.docs.to_owned(),
        pure: true,
        event: false,
        dynamic: false,
        exec_in: Vec::new(),
        exec_out: Vec::new(),
        inputs: op
            .inputs
            .iter()
            .map(|p| PinDef {
                name: p.name.to_owned(),
                ty: pin_type(p.ty),
                required: p.fallback == Fallback::Required,
            })
            .collect(),
        outputs: op
            .outputs
            .iter()
            .map(|o| PinDef {
                name: o.name.to_owned(),
                ty: out_type(op.result, o.sel),
                required: false,
            })
            .collect(),
        more_exec_out: None,
        more_inputs: None,
    }
}

fn width_type(w: u8) -> PinType {
    match w {
        1 => PinType::F32,
        2 => PinType::Vec2,
        3 => PinType::Vec3,
        _ => PinType::Vec4,
    }
}

fn pin_type(ty: PinTy) -> PinType {
    match ty {
        PinTy::Num | PinTy::Point => PinType::Generic(GenericKind::Numeric),
        PinTy::Texture => PinType::AssetRef,
        fixed => width_type(fixed.width().unwrap_or(1)),
    }
}

fn out_type(result: Res, sel: Sel) -> PinType {
    match (result, sel) {
        (Res::Texture, _) => PinType::AssetRef,
        (Res::Generic, Sel::All) => PinType::Generic(GenericKind::Numeric),
        (Res::Fixed(w), s) => width_type(s.width(w)),
        (Res::Generic, s) => width_type(s.width(4)),
    }
}
