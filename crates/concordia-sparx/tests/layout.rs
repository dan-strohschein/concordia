//! Attribute layouts (M11 11.2): built-ins, pruning, determinism and agreement with Slang.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use concordia_shaders::{
    CompileRequest, FieldLayout, Layout, ShaderCompiler, ShaderStruct, SlangToolchain,
    SlangcCompiler, Stage, Target, check_layout,
};
use concordia_sparx::format::AttrType;
use concordia_sparx::layout::{AttributeLayout, AttributeUse, Builtin};
use proptest::prelude::*;

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

fn uses(reads: &[&str], writes: &[&str], defaults: &[&str]) -> AttributeUse {
    AttributeUse {
        reads: set(reads),
        writes: set(writes),
        defaults: set(defaults),
    }
}

fn custom(attrs: &[(&str, AttrType)]) -> BTreeMap<String, AttrType> {
    attrs.iter().map(|(n, t)| ((*n).to_owned(), *t)).collect()
}

fn names(layout: &AttributeLayout) -> Vec<&str> {
    layout.regions().iter().map(|r| r.name.as_str()).collect()
}

#[test]
fn builtin_attributes_are_always_present_and_ordered() {
    let layout = AttributeLayout::new(64, &BTreeMap::new(), &[]).unwrap();
    assert_eq!(
        names(&layout),
        ["position", "velocity", "age", "lifetime", "id"]
    );
    let all = AttributeLayout::new(
        64,
        &custom(&[("heat", AttrType::F32), ("anchor", AttrType::Float3)]),
        &[uses(
            &[],
            &[
                "spawn_index",
                "heat",
                "ribbon_id",
                "mass",
                "rotation",
                "size",
                "color",
                "anchor",
            ],
            &[],
        )],
    )
    .unwrap();
    assert_eq!(
        names(&all),
        [
            "position",
            "velocity",
            "age",
            "lifetime",
            "id",
            "color",
            "size",
            "rotation",
            "mass",
            "ribbon_id",
            "spawn_index",
            "anchor",
            "heat"
        ]
    );
    let expected: Vec<&str> = Builtin::ALL.iter().map(|b| b.name()).collect();
    assert_eq!(&names(&all)[..Builtin::ALL.len()], expected.as_slice());
    let position = &all.regions()[0];
    assert_eq!(
        (position.ty, position.stride, position.offset),
        (AttrType::Float3, 16, 0)
    );
    assert!(
        all.regions()
            .iter()
            .all(|r| r.size == u64::from(r.stride) * 64)
    );
}

#[test]
fn unused_attributes_are_pruned() {
    let layout = AttributeLayout::new(
        8,
        &custom(&[("heat", AttrType::F32), ("unused", AttrType::Float4)]),
        &[
            uses(&[], &["heat", "color"], &[]),
            uses(&["heat", "color"], &[], &[]),
        ],
    )
    .unwrap();
    let found = names(&layout);
    assert!(
        found.contains(&"heat") && found.contains(&"color"),
        "{found:?}"
    );
    assert!(!found.contains(&"unused"), "{found:?}");
    for optional in ["size", "rotation", "mass", "ribbon_id", "spawn_index"] {
        assert!(!found.contains(&optional), "{optional} in {found:?}");
    }
    assert_eq!(
        layout.bytes_per_particle(),
        16 + 16 + 4 + 4 + 4 + 16 + 4,
        "position, velocity, age, lifetime, id, color, heat"
    );
}

#[test]
fn read_without_writer_or_default_is_an_error() {
    let attrs = custom(&[("heat", AttrType::F32)]);
    let errors = AttributeLayout::new(8, &attrs, &[uses(&["heat", "size"], &[], &[])]).unwrap_err();
    let paths: Vec<&str> = errors.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(
        paths,
        ["/attributes/heat", "/attributes/size"],
        "{errors:?}"
    );
    assert!(
        errors.iter().all(|e| e.message.contains("never written")),
        "{errors:?}"
    );

    // A declared default (from any user) makes the read fine, and the attribute is allocated.
    let layout = AttributeLayout::new(
        8,
        &attrs,
        &[uses(&["heat", "size"], &[], &["heat", "size"])],
    )
    .unwrap();
    assert!(names(&layout).contains(&"heat") && names(&layout).contains(&"size"));

    // Always-present built-ins are written by the simulation itself.
    AttributeLayout::new(8, &attrs, &[uses(&["age", "position"], &[], &[])]).unwrap();

    // An attribute neither built in nor declared is an error with a suggestion.
    let errors = AttributeLayout::new(8, &attrs, &[uses(&[], &["haet"], &[])]).unwrap_err();
    assert_eq!(errors[0].path, "/attributes/haet");
    assert_eq!(
        errors[0].suggestion.as_deref(),
        Some("did you mean `heat`?")
    );
}

const TYPES: [AttrType; 6] = [
    AttrType::F32,
    AttrType::Float2,
    AttrType::Float3,
    AttrType::Float4,
    AttrType::U32,
    AttrType::I32,
];

proptest! {
    #[test]
    fn layout_is_deterministic_and_independent_of_declaration_order(
        attrs in proptest::collection::btree_map("[a-z]{1,6}_x", 0usize..6, 0..8),
        optional in proptest::collection::vec(0usize..6, 0..6),
        capacity in 1u32..5000,
        seed in any::<u64>(),
    ) {
        let declared: BTreeMap<String, AttrType> =
            attrs.iter().map(|(n, t)| (n.clone(), TYPES[*t])).collect();
        let mut written: Vec<String> = declared.keys().cloned().collect();
        written.extend(optional.iter().map(|i| Builtin::ALL[5 + i].name().to_owned()));
        // The same uses, split across users and ordered differently.
        let one = vec![AttributeUse { writes: written.iter().cloned().collect(), ..Default::default() }];
        let mut shuffled = written.clone();
        let n = shuffled.len().max(1);
        shuffled.rotate_left((seed as usize) % n);
        if seed % 2 == 0 { shuffled.reverse(); }
        let many: Vec<AttributeUse> = shuffled
            .iter()
            .map(|w| AttributeUse { writes: [w.clone()].into(), ..Default::default() })
            .collect();
        let a = AttributeLayout::new(capacity, &declared, &one).unwrap();
        let b = AttributeLayout::new(capacity, &declared, &many).unwrap();
        prop_assert_eq!(&a, &b);
        prop_assert_eq!(a.slang_declarations(), b.slang_declarations());
        // Regions never overlap and respect their alignment.
        let mut end = 0u64;
        for r in a.regions() {
            prop_assert!(r.offset >= end);
            prop_assert_eq!(r.offset % u64::from(r.alignment()), 0);
            end = r.offset + r.size;
        }
        prop_assert!(a.pool_bytes() >= end);
    }
}

thread_local! {
    static MIRROR: RefCell<Option<Layout>> = const { RefCell::new(None) };
}

/// The layout's Rust description, fed to `check_layout` (which takes a type).
struct Mirror;

impl ShaderStruct for Mirror {
    fn layout() -> Layout {
        MIRROR.with(|m| m.borrow().clone().expect("mirror set"))
    }
}

fn reflected_pool(layout: &AttributeLayout, target: Target) -> concordia_shaders::StructLayout {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("probe.slang");
    let source = format!(
        "{}\nRWByteAddressBuffer particles;\n\n[shader(\"compute\")]\n[numthreads(1, 1, 1)]\n\
         void probe(uint3 id : SV_DispatchThreadID, uniform SparxPool push) {{\n    \
         float3 v = asfloat(particles.Load3(sparx_velocity_address(id.y, id.x)));\n    \
         particles.Store3(sparx_position_address(id.y, id.x), asuint(v + push.position[0]));\n    \
         float age = asfloat(particles.Load(sparx_age_address(id.y, id.x)));\n    \
         particles.Store(sparx_age_address(id.y, id.x), asuint(age + push.age[0]));\n}}\n",
        layout.slang_declarations()
    );
    std::fs::write(&path, source).unwrap();
    let compiler = SlangcCompiler::new(SlangToolchain::locate().expect("run `just slang-fetch`"));
    let module = compiler
        .compile(&CompileRequest {
            path,
            entry: "probe".into(),
            stage: Stage::Compute,
            target,
            defines: BTreeMap::new(),
            include_dirs: vec![concordia_shaders::builtin_dir()],
        })
        .unwrap_or_else(|e| panic!("{target:?}: {e}"));
    module.reflection.push.expect("the pool struct as push")
}

#[test]
fn layout_matches_slang_reflection() {
    // A capacity of 3 puts every region after a scalar one off a 16-byte boundary.
    let layout = AttributeLayout::new(
        3,
        &custom(&[
            ("heat", AttrType::F32),
            ("anchor", AttrType::Float3),
            ("tag", AttrType::I32),
        ]),
        &[uses(
            &[],
            &[
                "color",
                "size",
                "rotation",
                "mass",
                "ribbon_id",
                "spawn_index",
                "heat",
                "anchor",
                "tag",
            ],
            &[],
        )],
    )
    .unwrap();
    let rust = Layout {
        name: "SparxPool",
        size: usize::try_from(layout.pool_bytes()).unwrap(),
        fields: layout
            .regions()
            .iter()
            .map(|r| FieldLayout {
                name: r.name.clone(),
                offset: usize::try_from(r.offset).unwrap(),
                size: usize::try_from(r.size).unwrap(),
            })
            .collect(),
    };
    MIRROR.with(|m| *m.borrow_mut() = Some(rust));
    for target in [Target::Msl, Target::SpirV] {
        let reflected = reflected_pool(&layout, target);
        check_layout::<Mirror>(&reflected).unwrap_or_else(|e| panic!("{target:?}: {e}"));
    }

    // A wrong stride is caught by the same check.
    let mut wrong = Mirror::layout();
    wrong.fields[0].size = 12 * 3;
    MIRROR.with(|m| *m.borrow_mut() = Some(wrong));
    let error = check_layout::<Mirror>(&reflected_pool(&layout, Target::SpirV)).unwrap_err();
    assert!(error.to_string().contains("position"), "{error}");
}

#[test]
fn instances_own_whole_disjoint_slices() {
    let layout = AttributeLayout::new(100, &BTreeMap::new(), &[]).unwrap();
    assert_eq!(layout.pool_bytes(), 100 * (16 + 16 + 4 + 4 + 4));
    assert_eq!(layout.instance_offset(0), 0);
    assert_eq!(layout.instance_offset(3), 3 * layout.pool_bytes());
    let decl = layout.slang_declarations();
    assert!(
        decl.contains(&format!(
            "static const uint SPARX_POOL_BYTES = {};",
            layout.pool_bytes()
        )),
        "{decl}"
    );
    // One access path: kernels address the pool through `sparx_<name>_address` and the codegen
    // prelude's bindless accessors, never a `RWByteAddressBuffer` of the layout's own.
    assert!(
        decl.contains("uint sparx_age_address(uint instance, uint slot)"),
        "{decl}"
    );
    assert!(!decl.contains("RWByteAddressBuffer"), "{decl}");
    assert!(
        !decl.contains("sparx_load_") && !decl.contains("sparx_store_"),
        "{decl}"
    );
}

/// M21 21.112 (ADR-0547): a region knows whether a use writes it; one only read as zeroed
/// (`collide_plane`'s `size`) is allocated but unwritten.
#[test]
fn regions_record_whether_a_use_writes_them() {
    let layout = AttributeLayout::new(
        8,
        &BTreeMap::new(),
        &[
            uses(&["position", "size"], &["position"], &["size"]),
            uses(&[], &["color"], &[]),
        ],
    )
    .unwrap();
    let written = |name: &str| layout.region(name).map(|r| r.written);
    assert_eq!(written("size"), Some(false), "read as zeroed only");
    assert_eq!(written("color"), Some(true));
    assert_eq!(
        written("age"),
        Some(true),
        "always present: the simulation writes it"
    );
}
