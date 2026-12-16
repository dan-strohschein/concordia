//! Structural validation of `.vfx.ron` effects (M11 11.1a; module stacks and the contract, 11.1b).

use std::collections::BTreeSet;

use concordia_sparx::interface::{
    FrameData, FrameInputs, InstanceInputs, InterfaceRegistry, Requirement,
};
use concordia_sparx::{DiagnosticKind, InterfaceEnv, VfxDiagnostic, read_effect, validate_for};

/// A one-emitter effect with `emitter` spliced into the emitter's fields.
fn effect(params: &str, emitter: &str) -> String {
    format!(
        r#"Effect(version: 1, params: {{ {params} }}, emitters: {{ "e": Emitter(
            capacity: 64, bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)), {emitter}) }})"#
    )
}

fn errors(text: &str) -> Vec<VfxDiagnostic> {
    match read_effect(text) {
        Ok(effect) => panic!("expected errors, got {effect:?}"),
        Err(errors) => {
            assert!(errors.iter().all(|e| e.kind == DiagnosticKind::Schema));
            errors
        }
    }
}

fn paths(errors: &[VfxDiagnostic]) -> Vec<&str> {
    errors.iter().map(|e| e.path.as_str()).collect()
}

#[test]
fn unknown_fields_are_errors_with_their_path() {
    let found = errors(&effect(
        "",
        "colour: 1, spawn: [Burst(at: 0.0, count: 1, when: 2.0)]",
    ));
    let mut got = paths(&found);
    got.sort_unstable();
    assert_eq!(
        got,
        ["/emitters/e/colour", "/emitters/e/spawn/0/Burst/when"],
        "{found:#?}"
    );
    assert!(
        found.iter().all(|e| e.message.contains("unknown field")),
        "{found:#?}"
    );

    let top = errors(r#"Effect(version: 1, emiters: {}, emitters: {})"#);
    assert_eq!(paths(&top), ["/emiters"], "{top:#?}");
    assert_eq!(
        top[0].suggestion.as_deref(),
        Some("did you mean `emitters`?")
    );
}

#[test]
fn every_schema_error_is_reported_not_just_the_first() {
    // Shape errors: two unknown fields and an out-of-range capacity, in different emitters.
    let text = r#"Effect(version: 1, emitters: {
        "a": Emitter(capacity: 0, bounds: (min: (0.0, 0.0, 0.0), max: (1.0, 1.0, 1.0)), bogus: 1),
        "b": Emitter(capacity: 8, bounds: (min: (0.0, 0.0, 0.0), max: (1.0, 1.0, 1.0), extra: 2)),
    })"#;
    let found = errors(text);
    let mut got = paths(&found);
    got.sort_unstable();
    assert_eq!(
        got,
        [
            "/emitters/a/bogus",
            "/emitters/a/capacity",
            "/emitters/b/bounds/extra"
        ],
        "{found:#?}"
    );

    // Structural errors: a bad name, a reserved attribute, empty bounds, an unknown parameter.
    let text = r#"Effect(version: 1, params: { "bad name": F32(1.0) }, emitters: { "e": Emitter(
        capacity: 8, bounds: (min: (0.0, 0.0, 0.0), max: (1.0, 0.0, 1.0)),
        attributes: { "position": Float3 },
        update_stack: [(module: "builtin:vfx-module/drag", args: { "coefficient": Param(name: "drag") })],
    ) })"#;
    let found = errors(text);
    let mut got = paths(&found);
    got.sort_unstable();
    assert_eq!(
        got,
        [
            "/emitters/e/attributes/position",
            "/emitters/e/bounds",
            "/emitters/e/update_stack/0/args/coefficient/Param/name",
            "/params/bad name",
        ],
        "{found:#?}"
    );
    assert!(found.iter().all(|e| !e.message.is_empty()));
}

#[test]
fn unknown_param_reference_suggests_the_nearest_name() {
    let text = effect(
        r#""intensity": F32(1.0), "tint": Float4((1.0, 1.0, 1.0, 1.0))"#,
        r#"spawn: [Rate(per_second: Param(name: "intensty", scale: 10.0))]"#,
    );
    let found = errors(&text);
    assert_eq!(
        paths(&found),
        ["/emitters/e/spawn/0/Rate/per_second/Param/name"],
        "{found:#?}"
    );
    assert!(found[0].message.contains("intensty"), "{found:#?}");
    assert_eq!(
        found[0].suggestion.as_deref(),
        Some("did you mean `intensity`?")
    );
}

#[test]
fn capacity_and_rate_bounds_are_enforced() {
    let ok = |emitter: &str| read_effect(&effect("", emitter)).map(|_| ());
    let bad = |emitter: &str| {
        paths(&errors(&effect("", emitter)))
            .iter()
            .map(|p| p.to_string())
            .collect::<Vec<_>>()
    };
    let cap = |n: u64| {
        format!(
            r#"Effect(version: 1, emitters: {{ "e": Emitter(capacity: {n},
            bounds: (min: (0.0, 0.0, 0.0), max: (1.0, 1.0, 1.0))) }})"#
        )
    };

    // Capacity: 1..=4,194,304.
    assert!(read_effect(&cap(1)).is_ok());
    assert!(read_effect(&cap(4_194_304)).is_ok());
    for n in [0, 4_194_305, 1 << 40] {
        assert_eq!(
            paths(&errors(&cap(n))),
            ["/emitters/e/capacity"],
            "capacity {n}"
        );
    }

    // Rates: finite and at least 0, as literals or random ranges.
    assert!(ok("spawn: [Rate(per_second: Lit(F32(0.0)))]").is_ok());
    assert_eq!(
        bad("spawn: [Rate(per_second: Lit(F32(-1.0)))]"),
        ["/emitters/e/spawn/0/Rate/per_second/Lit"]
    );
    assert_eq!(
        bad("spawn: [PerDistance(per_metre: Lit(F32(-0.5)))]"),
        ["/emitters/e/spawn/0/PerDistance/per_metre/Lit"]
    );
    assert_eq!(
        bad("spawn: [Rate(per_second: Random(min: F32(-1.0), max: U32(3)))]"),
        [
            "/emitters/e/spawn/0/Rate/per_second/Random/min",
            "/emitters/e/spawn/0/Rate/per_second/Random/max"
        ]
    );
    assert_eq!(
        bad(r#"spawn: [Rate(per_second: Curve("asset:x"))]"#),
        ["/emitters/e/spawn/0/Rate/per_second"]
    );
    assert_eq!(
        bad("spawn: [Burst(at: -1.0, count: 3)]"),
        ["/emitters/e/spawn/0/Burst/at"]
    );

    // Bounds non-empty; duration and cull distance above 0.
    assert_eq!(
        paths(&errors(
            r#"Effect(version: 1, emitters: { "e": Emitter(capacity: 1,
            bounds: (min: (0.0, 0.0, 0.0), max: (0.0, 1.0, 1.0))) })"#
        )),
        ["/emitters/e/bounds"]
    );
    assert_eq!(bad("duration: Some(0.0)"), ["/emitters/e/duration"]);
    assert_eq!(
        bad("cull: Some((distance: -3.0))"),
        ["/emitters/e/cull/distance"]
    );
    // M21 21.22: a delay is finite and at least 0.
    assert_eq!(bad("delay: Some(-0.5)"), ["/emitters/e/delay"]);
}

// --- 11.1b: module stacks against their descriptors, and the contract ---

use concordia_sparx::layout::Builtin;
use concordia_sparx::module::{ModuleDescriptor, read_module};
use concordia_sparx::validate::{NoAssetModules, read_effect_with, validate_with};

const EMBERS: &str = include_str!("fixtures/embers.vfx.ron");
const SPARKS: &str = include_str!("fixtures/sparks.vfx.ron");
const SPARKS_HEAT: &str = "asset:0193c1d2-0000-7000-8000-0000000000a1";
const HEAT_SEED: &str = "asset:0193c1d2-0000-7000-8000-0000000000a2";

/// A test asset module: `heat_shimmer` reads and writes the custom `heat`, takes a `U32` `octaves`
/// in 1..=8 and a `Float4` `tint`.
fn heat_shimmer() -> ModuleDescriptor {
    read_module(
        r#"ModuleDescriptor(
            doc: "Shimmers a particle by its heat.",
            stages: [Update],
            reads: { "heat": F32 },
            writes: { "heat": F32 },
            params: {
                "octaves": (ty: U32, default: U32(2), range: Some((min: 1.0, max: 8.0)), doc: "Noise octaves."),
                "tint": (ty: Float4, default: Float4((1.0, 1.0, 1.0, 1.0)), doc: "A tint."),
            },
        )"#,
    )
    .expect("valid test module")
}

/// A test asset module: `heat_seed` writes the custom `heat` at spawn.
fn heat_seed() -> ModuleDescriptor {
    read_module(
        r#"ModuleDescriptor(doc: "Gives each new particle heat.", stages: [Spawn], writes: { "heat": F32 })"#,
    )
    .expect("valid test module")
}

/// Resolves `SPARKS_HEAT` to `heat_shimmer` and `HEAT_SEED` to `heat_seed`.
fn assets(reference: &str) -> Result<Option<ModuleDescriptor>, String> {
    Ok(match reference {
        SPARKS_HEAT => Some(heat_shimmer()),
        HEAT_SEED => Some(heat_seed()),
        _ => None,
    })
}

/// Every diagnostic `validate_with` finds in a one-emitter effect, with the test asset resolver.
fn module_errors(params: &str, emitter: &str) -> Vec<VfxDiagnostic> {
    match read_effect_with(&effect(params, emitter), &assets) {
        Ok(effect) => panic!("expected errors, got {effect:?}"),
        Err(errors) => errors,
    }
}

fn find<'a>(found: &'a [VfxDiagnostic], path: &str) -> &'a VfxDiagnostic {
    found
        .iter()
        .find(|e| e.path == path)
        .unwrap_or_else(|| panic!("no diagnostic at {path}: {found:#?}"))
}

#[test]
fn module_argument_type_mismatch_names_the_argument_and_expected_type() {
    let found = module_errors(
        r#""tint": Float4((1.0, 0.5, 0.2, 1.0))"#,
        &format!(
            r#"spawn_stack: [(module: "builtin:vfx-module/spawn_sphere", args: {{
                "radius": Lit(Float3((1.0, 1.0, 1.0))),
                "center": Param(name: "tint"),
            }}), (module: "{HEAT_SEED}")],
            attributes: {{ "heat": F32 }},
            update_stack: [
                (module: "builtin:vfx-module/drag", args: {{ "coefficient": Random(min: U32(1), max: U32(2)) }}),
                (module: "{SPARKS_HEAT}", args: {{ "octaves": Curve("asset:c"), "tint": Texture("asset:t") }}),
            ]"#
        ),
    );
    let mut got = paths(&found);
    got.sort_unstable();
    assert_eq!(
        got,
        [
            "/emitters/e/spawn_stack/0/args/center/Param/name",
            "/emitters/e/spawn_stack/0/args/radius/Lit",
            "/emitters/e/update_stack/0/args/coefficient/Random",
            "/emitters/e/update_stack/1/args/octaves/Curve",
            "/emitters/e/update_stack/1/args/tint/Texture",
        ],
        "{found:#?}"
    );
    assert!(found.iter().all(|e| e.kind == DiagnosticKind::Schema));

    let radius = find(&found, "/emitters/e/spawn_stack/0/args/radius/Lit");
    assert!(
        radius.message.contains("`radius`")
            && radius.message.contains("F32")
            && radius.message.contains("Float3"),
        "{radius:#?}"
    );
    assert_eq!(radius.suggestion.as_deref(), Some("write it as `F32(..)`"));

    let center = find(&found, "/emitters/e/spawn_stack/0/args/center/Param/name");
    assert!(
        center.message.contains("`center`")
            && center.message.contains("`tint`")
            && center.message.contains("Float3")
            && center.message.contains("Float4"),
        "{center:#?}"
    );
    let coefficient = find(&found, "/emitters/e/update_stack/0/args/coefficient/Random");
    assert!(
        coefficient.message.contains("`coefficient`") && coefficient.message.contains("F32"),
        "{coefficient:#?}"
    );
    let octaves = find(&found, "/emitters/e/update_stack/1/args/octaves/Curve");
    assert!(
        octaves.message.contains("`octaves`") && octaves.message.contains("U32"),
        "{octaves:#?}"
    );
}

#[test]
fn module_argument_literals_stay_inside_the_parameter_range() {
    let found = module_errors(
        "",
        &format!(
            r#"spawn_stack: [(module: "builtin:vfx-module/spawn_sphere", args: {{ "radius": Lit(F32(-1.0)) }}), (module: "{HEAT_SEED}")],
            attributes: {{ "heat": F32 }},
            update_stack: [
                (module: "builtin:vfx-module/drag", args: {{ "coefficient": Random(min: F32(0.5), max: F32(5000.0)) }}),
                (module: "{SPARKS_HEAT}", args: {{ "octaves": Lit(U32(9)), "tint": Lit(Float4((1.0, 1.0, 1.0, 1.0))) }}),
                (module: "builtin:vfx-module/color_over_life", args: {{ "start": Lit(Float4((1.0, 2000.0, 1.0, 1.0))) }}),
            ]"#
        ),
    );
    let mut got = paths(&found);
    got.sort_unstable();
    assert_eq!(
        got,
        [
            "/emitters/e/spawn_stack/0/args/radius/Lit",
            "/emitters/e/update_stack/0/args/coefficient/Random/max",
            "/emitters/e/update_stack/1/args/octaves/Lit",
            "/emitters/e/update_stack/2/args/start/Lit",
        ],
        "{found:#?}"
    );
    let radius = find(&found, "/emitters/e/spawn_stack/0/args/radius/Lit");
    assert!(radius.message.contains("[0, 1000]"), "{radius:#?}");
}

#[test]
fn unknown_module_suggests_the_nearest_builtin() {
    let found = module_errors(
        "",
        r#"update_stack: [
            (module: "builtin:vfx-module/gravty"),
            (module: "asset:0193c1d2-0000-7000-8000-00000000dead"),
            (module: "gravity"),
        ]"#,
    );
    assert_eq!(
        paths(&found),
        [
            "/emitters/e/update_stack/0/module",
            "/emitters/e/update_stack/1/module",
            "/emitters/e/update_stack/2/module",
        ],
        "{found:#?}"
    );
    assert!(found.iter().all(|e| e.kind == DiagnosticKind::Schema));
    assert!(found[0].message.contains("gravty"), "{found:#?}");
    assert_eq!(
        found[0].suggestion.as_deref(),
        Some("did you mean `builtin:vfx-module/gravity`?")
    );
    assert!(found[1].message.contains("00000000dead"), "{found:#?}");
    assert_eq!(
        found[2].suggestion.as_deref(),
        Some("did you mean `builtin:vfx-module/gravity`?")
    );
}

#[test]
fn unresolvable_asset_modules_are_diagnostics() {
    let text = effect(
        "",
        &format!(r#"update_stack: [(module: "{SPARKS_HEAT}")], attributes: {{ "heat": F32 }}"#),
    );
    // Without a resolver, no asset module resolves.
    let found = read_effect_with(&text, &NoAssetModules).expect_err("unresolved");
    assert_eq!(paths(&found), ["/emitters/e/update_stack/0/module"]);
    // A resolver's failure is reported with its reason.
    let broken =
        |_: &str| -> Result<Option<ModuleDescriptor>, String> { Err("bad descriptor".into()) };
    let found = read_effect_with(&text, &broken).expect_err("unresolved");
    assert_eq!(paths(&found), ["/emitters/e/update_stack/0/module"]);
    assert!(found[0].message.contains("bad descriptor"), "{found:#?}");
}

#[test]
fn unknown_module_argument_suggests_the_nearest_parameter() {
    let found = module_errors(
        "",
        r#"spawn_stack: [(module: "builtin:vfx-module/init_lifetime", args: { "longest": Lit(F32(2.0)), "min": Lit(F32(1.0)) })],
        update_stack: [(module: "builtin:vfx-module/drag", args: { "coeficient": Lit(F32(0.5)) })]"#,
    );
    assert_eq!(
        paths(&found),
        [
            "/emitters/e/spawn_stack/0/args/min",
            "/emitters/e/update_stack/0/args/coeficient",
        ],
        "{found:#?}"
    );
    assert!(found[0].message.contains("`min`"), "{found:#?}");
    assert_eq!(
        found[0].suggestion.as_deref(),
        Some("expected one of longest, shortest")
    );
    assert_eq!(
        found[1].suggestion.as_deref(),
        Some("did you mean `coefficient`?")
    );
}

#[test]
fn missing_arguments_take_the_parameter_default() {
    let text = effect(
        "",
        r#"spawn_stack: [(module: "builtin:vfx-module/spawn_sphere"), (module: "builtin:vfx-module/init_lifetime")],
        update_stack: [(module: "builtin:vfx-module/gravity", args: {})]"#,
    );
    assert_eq!(read_effect_with(&text, &NoAssetModules).map(|_| ()), Ok(()));
}

#[test]
fn contract_problems_are_reported_by_validate() {
    let found = module_errors(
        "",
        &format!(
            r#"attributes: {{ "heat": F32 }},
            spawn_stack: [(module: "builtin:vfx-module/gravity")],
            update_stack: [(module: "{SPARKS_HEAT}")]"#
        ),
    );
    assert_eq!(
        paths(&found),
        ["/emitters/e/spawn_stack/0", "/emitters/e/update_stack/0"],
        "{found:#?}"
    );
    assert!(
        found.iter().all(|e| e.kind == DiagnosticKind::Contract),
        "{found:#?}"
    );
    assert!(found[1].message.contains("`heat`"), "{found:#?}");
    // The structural `validate` doesn't look at modules.
    let effect = read_effect(&effect(
        "",
        r#"spawn_stack: [(module: "builtin:vfx-module/gravity")]"#,
    ))
    .expect("structurally valid");
    assert!(concordia_sparx::validate(&effect).is_empty());
    assert_eq!(validate_with(&effect, &NoAssetModules).len(), 1);
}

#[test]
fn every_layout_builtin_is_rejected_as_a_custom_attribute() {
    let names: Vec<String> = Builtin::ALL
        .iter()
        .map(|b| b.name().to_owned())
        .chain(["Ribbon_Id".to_owned(), "alive".to_owned()])
        .collect();
    for name in names {
        let found = errors(&effect("", &format!(r#"attributes: {{ "{name}": F32 }}"#)));
        assert_eq!(
            paths(&found),
            [format!("/emitters/e/attributes/{name}")],
            "{name}: {found:#?}"
        );
    }
    assert!(read_effect(&effect("", r#"attributes: { "seed": U32 }"#)).is_ok());
}

#[test]
fn sparks_fixture_validates_against_its_modules() {
    let effect = read_effect_with(SPARKS, &assets).expect("valid against the built-ins");
    assert!(validate_with(&effect, &assets).is_empty());
}

#[test]
fn module_needing_an_unavailable_interface_is_a_contract_error() {
    // Against an engine with no data interfaces, `transform` is missing.
    let text = effect(
        "",
        r#"spawn_stack: [(module: "builtin:vfx-module/inherit_velocity")]"#,
    );
    let effect = read_effect(&text).unwrap();
    let none = InterfaceEnv::of(&InterfaceRegistry::new(), &BTreeSet::new());
    let found = validate_for(&effect, &assets, &none);
    let problem = find(&found, "/emitters/e/spawn_stack/0");
    assert_eq!(problem.kind, DiagnosticKind::Contract);
    assert!(problem.message.contains("`transform`"), "{found:#?}");
    // The built-in registry has it.
    assert!(validate_with(&effect, &assets).is_empty());
}

#[test]
fn sdf_interface_falls_back_cleanly_without_the_clipmap() {
    let text = effect(
        "",
        r#"update_stack: [(module: "builtin:vfx-module/collide_sdf")]"#,
    );
    let effect = read_effect(&text).unwrap();
    // The effect file is valid; an engine without the clipmap (Photon off) can't run it.
    assert!(validate_with(&effect, &assets).is_empty());
    let registry = InterfaceRegistry::builtins();
    let photon_off = InterfaceEnv::of(&registry, &BTreeSet::new());
    let found = validate_for(&effect, &assets, &photon_off);
    assert_eq!(paths(&found), ["/emitters/e/update_stack/0"], "{found:#?}");
    let problem = &found[0];
    assert_eq!(problem.kind, DiagnosticKind::Contract);
    for part in [
        "collide_sdf",
        "`scene_sdf`",
        "distance field clipmap",
        "Photon",
    ] {
        assert!(
            problem.message.contains(part),
            "{part}: {}",
            problem.message
        );
    }
    let suggestion = problem.suggestion.as_deref().unwrap_or_default();
    assert!(suggestion.contains("`scene_depth`"), "{suggestion}");
    // With the clipmap, nothing is wrong; and binding without it names the requirement too.
    let photon_on = InterfaceEnv::of(&registry, &[Requirement::SdfClipmap].into());
    assert!(validate_for(&effect, &assets, &photon_on).is_empty());
    let instance = InstanceInputs::default();
    let frame = FrameData::default();
    let inputs = FrameInputs {
        effect: &effect,
        emitter: "e",
        instance: &instance,
        frame: &frame,
    };
    let e = registry
        .get("scene_sdf")
        .unwrap()
        .bind(&inputs)
        .unwrap_err();
    assert!(e.to_string().contains("distance field clipmap"), "{e}");
}

#[test]
fn curve_text_and_bindings_are_checked_in_module_arguments() {
    let found = errors(&effect(
        "",
        r#"update_stack: [(module: "builtin:vfx-module/color_over_life", args: {
            "start": Curve("0.0: (1.0, 1.0, 1.0, 1.0), 0.5: 2.0"),
            "end": Bind("Health/current") })]"#,
    ));
    assert_eq!(
        paths(&found),
        [
            "/emitters/e/update_stack/0/args/end",
            "/emitters/e/update_stack/0/args/start/Curve"
        ],
        "{found:#?}"
    );
    assert!(
        found[0].message.contains("VfxEffect.params"),
        "{}",
        found[0].message
    );
    assert!(
        found[1].message.contains("components"),
        "{}",
        found[1].message
    );
    // Well-formed curve text and curve assets pass.
    let ok = effect(
        "",
        r#"update_stack: [(module: "builtin:vfx-module/color_over_life", args: {
            "start": Curve("0.0: (1.0, 1.0, 1.0, 1.0), 1.0: (0.0, 0.0, 0.0, 0.0)"),
            "end": Curve("asset:0193c1d3-0000-7000-8000-000000000001") })]"#,
    );
    let effect = read_effect(&ok).unwrap();
    assert!(validate_with(&effect, &assets).is_empty());
}

#[test]
fn embers_fixture_reports_the_modules_it_lacks() {
    // The outline's example names an asset module that doesn't exist and the outline's argument
    // names (`min`, `max`, `gradient`), not the built-ins'.
    let embers = read_effect(EMBERS).expect("structurally valid");
    let found = validate_with(&embers, &NoAssetModules);
    assert_eq!(
        paths(&found),
        [
            "/emitters/embers/spawn_stack/1/args/max",
            "/emitters/embers/spawn_stack/1/args/min",
            "/emitters/embers/update_stack/3/module",
            "/emitters/embers/update_stack/4/args/gradient",
        ],
        "{found:#?}"
    );
    assert!(found.iter().all(|e| e.kind == DiagnosticKind::Schema));
}

/// A sprite reads its size and color from attributes that exist with the types it reads (M11
/// 11.8); its fade distance is positive and a fixed facing axis is a direction.
#[test]
fn sprite_renderer_settings_are_checked() {
    let sprite = |fields: &str| {
        format!(
            r#"attributes: {{ "tint": Float4, "big": F32 }},
            renderers: [Sprite(material: "asset:0193c1d4-0000-7000-8000-000000000001",
                blend: PremultipliedAlpha, lighting: Unlit, facing: Camera, sort: ViewDepth{fields})]"#
        )
    };
    let bad = |fields: &str| {
        paths(&errors(&effect("", &sprite(fields))))
            .iter()
            .map(|p| p.to_string())
            .collect::<Vec<_>>()
    };
    assert!(read_effect(&effect("", &sprite(""))).is_ok());
    assert!(
        read_effect(&effect(
            "",
            &sprite(r#", color_attr: "tint", soft_fade: Some(0.5)"#)
        ))
        .is_ok()
    );
    assert!(
        read_effect(&effect(
            "",
            &sprite(", flipbook: Some((columns: 4, rows: 2))")
        ))
        .is_ok()
    );
    assert_eq!(
        bad(r#", size_attr: "big""#),
        ["/emitters/e/renderers/0/Sprite/size_attr"]
    );
    let typo = errors(&effect("", &sprite(r#", color_attr: "tnit""#)));
    assert_eq!(paths(&typo), ["/emitters/e/renderers/0/Sprite/color_attr"]);
    assert_eq!(typo[0].suggestion.as_deref(), Some("did you mean `tint`?"));
    assert_eq!(
        bad(", soft_fade: Some(0.0)"),
        ["/emitters/e/renderers/0/Sprite/soft_fade"]
    );
    let axis = errors(&effect(
        "",
        &sprite("").replace("facing: Camera", "facing: Axis((0.0, 0.0, 0.0))"),
    ));
    assert_eq!(paths(&axis), ["/emitters/e/renderers/0/Sprite/facing/Axis"]);
    // `lighting` has no default (Q16).
    let missing = errors(&effect("", &sprite("").replace("lighting: Unlit, ", "")));
    assert!(
        missing.iter().any(|d| d.message.contains("lighting")),
        "{missing:#?}"
    );
}

/// Sprites cast shadows only when asked (M10 10.3b): `cast_shadows` is off by default, and an
/// additive sprite, which adds light and absorbs none, can't turn it on.
#[test]
fn sprite_cast_shadows_is_opt_in_and_refused_on_additive() {
    let sprite = |blend: &str, fields: &str| {
        effect(
            "",
            &format!(
                r#"renderers: [Sprite(material: "asset:0193c1d4-0000-7000-8000-000000000001",
                blend: {blend}, lighting: Unlit, facing: Camera, sort: None{fields})]"#
            ),
        )
    };
    let casts = |text: &str| match &read_effect(text).expect("valid").emitters["e"].renderers[0] {
        concordia_sparx::format::RendererDesc::Sprite { cast_shadows, .. } => *cast_shadows,
        other => panic!("a sprite, got {other:?}"),
    };
    assert!(!casts(&sprite("PremultipliedAlpha", "")), "off by default");
    assert!(casts(&sprite("PremultipliedAlpha", ", cast_shadows: true")));
    assert!(casts(&sprite("AlphaClip", ", cast_shadows: true")));
    assert!(!casts(&sprite("Additive", ", cast_shadows: false")));
    let additive = errors(&sprite("Additive", ", cast_shadows: true"));
    assert_eq!(
        paths(&additive),
        ["/emitters/e/renderers/0/Sprite/cast_shadows"]
    );
    assert!(
        additive[0].message.contains("additive"),
        "{:?}",
        additive[0].message
    );
}

/// A ribbon's width attribute is an `F32` or `Float2`, its color a `Float4`, its tile length and
/// gap positive and its axis a direction (11.9).
#[test]
fn ribbon_renderer_settings_are_checked() {
    let ribbon = |fields: &str| {
        format!(
            r#"attributes: {{ "tint": Float4, "thick": F32, "flag": U32 }},
            renderers: [Ribbon(material: "asset:0193c1d4-0000-7000-8000-000000000001",
                blend: PremultipliedAlpha, lighting: Unlit, uv: Stretch, facing: Camera,
                max_segments: 64, max_gap: 0.5{fields})]"#
        )
    };
    let bad = |text: String| {
        paths(&errors(&effect("", &text)))
            .iter()
            .map(|p| p.to_string())
            .collect::<Vec<_>>()
    };
    assert!(read_effect(&effect("", &ribbon(""))).is_ok());
    assert!(
        read_effect(&effect(
            "",
            &ribbon(r#", width_attr: "thick", color_attr: "tint""#)
        ))
        .is_ok()
    );
    assert_eq!(
        bad(ribbon(r#", width_attr: "flag""#)),
        ["/emitters/e/renderers/0/Ribbon/width_attr"]
    );
    assert_eq!(
        bad(ribbon(r#", color_attr: "thick""#)),
        ["/emitters/e/renderers/0/Ribbon/color_attr"]
    );
    assert_eq!(
        bad(ribbon("").replace("uv: Stretch", "uv: Tile(0.0)")),
        ["/emitters/e/renderers/0/Ribbon/uv/Tile"]
    );
    assert_eq!(
        bad(ribbon("").replace("max_gap: 0.5", "max_gap: 0.0")),
        ["/emitters/e/renderers/0/Ribbon/max_gap"]
    );
    assert_eq!(
        bad(ribbon("").replace("facing: Camera", "facing: Axis((0.0, 0.0, 0.0))")),
        ["/emitters/e/renderers/0/Ribbon/facing/Axis"]
    );
}

/// M21 21.47: a warmup and a burst period are positive, a sprite pivot is finite, a custom
/// facing's vectors are directions, a dynamic parameter attribute is a Float4, and a mesh pose
/// has a unit rotation, a finite scale and a spin direction.
#[test]
fn parity_settings_are_checked() {
    let sprite = |fields: &str| {
        format!(
            r#"attributes: {{ "dynamic_param": Float4, "big": F32 }},
            renderers: [Sprite(material: "asset:0193c1d4-0000-7000-8000-000000000001",
                blend: PremultipliedAlpha, lighting: Unlit, sort: None{fields})]"#
        )
    };
    let mesh = |fields: &str| {
        format!(
            r#"renderers: [Mesh(mesh: "builtin:mesh/cube", lighting: Unlit, orient: Rotation,
                sort: None{fields})]"#
        )
    };
    let bad = |emitter: &str| paths(&errors(&effect("", emitter))).join(" ");
    let good = |emitter: &str| read_effect(&effect("", emitter)).map(|_| ()).unwrap();
    good(&sprite(
        ", facing: Custom(up: (0.0, 1.0, 0.0), normal: (0.0, 0.0, 1.0)), pivot: (0.5, 1.0), \
         sort_order: 2",
    ));
    good(&mesh(
        ", rotation: (0.0, 0.0, 0.70710677, 0.70710677), scale: (1.0, 2.0, 0.5), \
         spin_axis: (0.0, 0.0, 1.0)",
    ));
    assert_eq!(
        bad(&sprite(
            ", facing: Custom(up: (0.0, 0.0, 0.0), normal: (0.0, 0.0, 1.0))"
        )),
        "/emitters/e/renderers/0/Sprite/facing/Custom/up"
    );
    assert_eq!(
        bad(&sprite(r#", facing: Camera, param_attr: "big""#)),
        "/emitters/e/renderers/0/Sprite/param_attr"
    );
    assert_eq!(
        bad(&mesh(", rotation: (0.0, 0.0, 1.0, 1.0)")),
        "/emitters/e/renderers/0/Mesh/rotation"
    );
    assert_eq!(
        bad(&mesh(", spin_axis: (0.0, 0.0, 0.0)")),
        "/emitters/e/renderers/0/Mesh/spin_axis"
    );
    assert_eq!(
        bad("spawn: [Burst(at: 0.0, count: 1, every: Some(0.0))]"),
        "/emitters/e/spawn/0/Burst/every"
    );
    let warm = r#"Effect(version: 1, warmup: Some(-1.0), emitters: {})"#;
    assert_eq!(paths(&errors(warm)), ["/warmup"]);
}

/// Two emitters, `src` and `trail`, with `src_fields` and `trail_fields` spliced in.
fn sourced(src_fields: &str, trail_fields: &str) -> String {
    format!(
        r#"Effect(version: 1, emitters: {{
            "src": Emitter(capacity: 8, bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)),
                {src_fields}),
            "trail": Emitter(capacity: 64, bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)),
                {trail_fields}),
        }})"#
    )
}

#[test]
fn spawning_from_another_emitters_particles_is_checked() {
    let good = sourced(
        "spawn: [Burst(at: 0.0, count: 2)]",
        r#"spawn: [FromParticles(emitter: "src", count: 2)]"#,
    );
    let effect = read_effect(&good).expect("a source and its trail");
    assert_eq!(effect.emitters["trail"].source(), Some("src"));
    assert_eq!(effect.emitters["trail"].per_source(), 2);
    assert_eq!(effect.emitters["src"].per_source(), 0);
    let at = |src: &str, trail: &str| {
        let found = errors(&sourced(src, trail));
        let mut got: Vec<String> = paths(&found).iter().map(|p| p.to_string()).collect();
        got.sort_unstable();
        got
    };
    let path = "/emitters/trail/spawn/0/FromParticles/emitter";
    assert_eq!(
        at("", r#"spawn: [FromParticles(emitter: "nobody", count: 1)]"#),
        [path],
        "an unknown source"
    );
    assert_eq!(
        at("", r#"spawn: [FromParticles(emitter: "trail", count: 1)]"#),
        [path],
        "itself"
    );
    assert_eq!(
        at(
            "sim_space: Local",
            r#"spawn: [FromParticles(emitter: "src", count: 1)]"#
        ),
        [path],
        "another space"
    );
    assert_eq!(
        at(
            r#"spawn: [FromParticles(emitter: "trail", count: 1)]"#,
            r#"spawn: [FromParticles(emitter: "src", count: 1)]"#
        ),
        ["/emitters/src/spawn/0/FromParticles/emitter", path],
        "a chain"
    );
    assert_eq!(
        at(
            "",
            r#"spawn: [FromParticles(emitter: "src", count: 1), Rate(per_second: Lit(F32(1.0)))]"#
        ),
        ["/emitters/trail/spawn"],
        "other rules beside it"
    );
    assert_eq!(
        at("", r#"spawn: [FromParticles(emitter: "src", count: 0)]"#),
        ["/emitters/trail/spawn/0/FromParticles/count"],
        "no particles per source particle"
    );
}

#[test]
fn burst_ranges_and_time_scales_are_checked() {
    assert!(
        read_effect(&effect(
            "",
            "spawn: [Burst(at: 0.0, count: 2, most: Some(5))]"
        ))
        .is_ok()
    );
    assert!(read_effect(&effect("", "time_scale: Some(2.5)")).is_ok());
    let found = errors(&effect(
        "",
        "time_scale: Some(0.0), spawn: [Burst(at: 0.0, count: 5, most: Some(2))]",
    ));
    let mut got = paths(&found);
    got.sort_unstable();
    assert_eq!(
        got,
        ["/emitters/e/spawn/0/Burst/most", "/emitters/e/time_scale"],
        "{found:#?}"
    );
}
