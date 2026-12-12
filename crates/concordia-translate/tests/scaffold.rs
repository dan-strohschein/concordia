//! Scaffolds that fail first (M5 5.7; M2 2.2): one `todo!` test per GDScript suite label, and a
//! typed Rust module skeleton per script.

mod common;

use common::{mini_file, structure_of};
use concordia_translate::scaffold;

/// The `fn`s of a Rust file with their doc attributes' text and their last statement.
fn functions(text: &str) -> Vec<(String, Vec<String>, String)> {
    let file = syn::parse_file(text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    let mut out = Vec::new();
    collect(&file.items, &mut out);
    out
}

fn collect(items: &[syn::Item], out: &mut Vec<(String, Vec<String>, String)>) {
    for item in items {
        match item {
            syn::Item::Fn(f) => out.push((
                f.sig.ident.to_string(),
                docs(&f.attrs),
                last_statement(&f.block),
            )),
            syn::Item::Impl(i) => {
                for it in &i.items {
                    if let syn::ImplItem::Fn(f) = it {
                        out.push((
                            f.sig.ident.to_string(),
                            docs(&f.attrs),
                            last_statement(&f.block),
                        ));
                    }
                }
            }
            syn::Item::Mod(m) => {
                if let Some((_, items)) = &m.content {
                    collect(items, out);
                }
            }
            _ => {}
        }
    }
}

fn docs(attrs: &[syn::Attribute]) -> Vec<String> {
    attrs
        .iter()
        .filter(|a| a.path().is_ident("doc") || a.path().is_ident("test"))
        .map(quote_attr)
        .collect()
}

fn quote_attr(a: &syn::Attribute) -> String {
    match &a.meta {
        syn::Meta::NameValue(nv) => match &nv.value {
            syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(s),
                ..
            }) => s.value(),
            _ => String::new(),
        },
        syn::Meta::Path(p) if p.is_ident("test") => "#[test]".into(),
        _ => String::new(),
    }
}

fn last_statement(block: &syn::Block) -> String {
    block
        .stmts
        .last()
        .map(|s| match s {
            syn::Stmt::Macro(m) => m.mac.path.segments.last().unwrap().ident.to_string(),
            syn::Stmt::Expr(syn::Expr::Macro(m), _) => {
                m.mac.path.segments.last().unwrap().ident.to_string()
            }
            _ => "other".into(),
        })
        .unwrap_or_default()
}

#[test]
fn scaffold_suite_emits_one_failing_test_per_label() {
    let text = scaffold::suite(&mini_file("tests/test_weapon.gd"), "Weapon").unwrap();
    let fns = functions(&text);
    let names: Vec<&str> = fns.iter().map(|(n, _, _)| n.as_str()).collect();
    assert_eq!(
        names,
        [
            "plain_hits_deal_the_base_damage",
            "crits_double_the_damage",
            "the_starter_is_the_sword"
        ]
    );
    for ((_, attrs, last), label) in fns.iter().zip([
        "plain hits deal the base damage",
        "crits double the damage",
        "the starter is the sword",
    ]) {
        assert!(attrs.contains(&"#[test]".to_owned()), "{attrs:?}");
        assert!(
            attrs.iter().any(|d| d.trim() == format!("label: {label}")),
            "the label verbatim in a #[doc]: {attrs:?}"
        );
        assert_eq!(last, "todo", "the scaffold fails first");
        assert!(
            text.contains(&format!("todo!(\"port: {label}\")")),
            "{text}"
        );
    }
    assert!(
        text.contains("// equal(weapon.roll(rng), 4, \"always crits\")"),
        "{text}"
    );
    assert!(
        text.contains("// var rng := RandomNumberGenerator.new()"),
        "set-up lines before the first label go in every test: {text}"
    );
    assert!(text.contains("concordia_translate_harness"), "{text}");
    assert_eq!(
        text,
        scaffold::suite(&mini_file("tests/test_weapon.gd"), "Weapon").unwrap(),
        "deterministic"
    );
}

#[test]
fn suite_labels_that_collide_or_are_not_identifiers_stay_distinct() {
    let src = "extends TestBase\n\nfunc run() -> void:\n\ttest(\"2 + 2\")\n\tcheck(true, \"a\")\n\ttest(\"2 - 2\")\n\tcheck(true, \"b\")\n\ttest(\"fn\")\n\tcheck(true, \"c\")\n";
    let text = scaffold::suite(src, "Math").unwrap();
    let names: Vec<String> = functions(&text).into_iter().map(|(n, _, _)| n).collect();
    assert_eq!(names, ["t_2_2", "t_2_2_2", "r#fn"]);
    let err = scaffold::suite("extends TestBase\n\nfunc run():\n\tpass\n", "None").unwrap_err();
    assert!(err.to_string().contains("no test(\"label\")"), "{err}");
}

#[test]
fn scaffold_module_emits_typed_skeleton() {
    let s = structure_of("scripts/hero.gd");
    let text = scaffold::module(&s, "res://scripts/hero.gd").unwrap();
    let file = syn::parse_file(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    let structs: Vec<String> = file
        .items
        .iter()
        .filter_map(|i| match i {
            syn::Item::Struct(s) => Some(s.ident.to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(structs, ["Hero", "HeroStats"]);
    assert!(
        text.contains("#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]"),
        "{text}"
    );
    assert!(
        text.contains("pub Health: i64,"),
        "PascalCase export names are kept: {text}"
    );
    assert!(text.contains("#[allow(non_snake_case)]"), "{text}");
    assert!(text.contains("pub armor: f64,"), "{text}");
    assert!(
        !text.contains("pub gem:"),
        "@onready node lookups aren't serialized fields: {text}"
    );
    let fns = functions(&text);
    let names: Vec<&str> = fns.iter().map(|(n, _, _)| n.as_str()).collect();
    for want in [
        "clamp_health",
        "ready",
        "physics_process",
        "take_hit",
        "on_hit",
        "record",
    ] {
        assert!(names.contains(&want), "{want} in {names:?}");
    }
    let src = mini_file("scripts/hero.gd");
    let take_hit = src
        .lines()
        .position(|l| l.starts_with("func take_hit"))
        .unwrap()
        + 1;
    for (name, docs, last) in &fns {
        assert_eq!(last, "todo", "{name} starts as todo!()");
        if name == "take_hit" {
            assert!(
                docs.iter()
                    .any(|d| d.contains(&format!("res://scripts/hero.gd:{take_hit}"))),
                "spans point at the GDScript: {docs:?}"
            );
        }
    }
    assert!(text.contains("pub enum State"), "{text}");
    assert!(text.contains("pub const MAX_HEALTH: i64 = 10;"), "{text}");
}

/// camelCase names split at their humps (`takeDamage` → `take_damage`), as snake_case does.
#[test]
fn scaffold_names_split_camel_case() {
    let maps = concordia_translate::maps::Maps::builtin().unwrap();
    let source = "extends Node\n\nfunc takeDamage(hitPoints: int) -> void:\n\tpass\n";
    let s = concordia_translate::gdscript::structure(source, &maps.api).unwrap();
    let text = scaffold::module(&s, "res://scripts/camel.gd").unwrap();
    assert!(
        text.contains("pub fn take_damage(&mut self, hitPoints: i64)"),
        "{text}"
    );
    let suite = scaffold::suite(
        "extends Node\n\nfunc run() -> void:\n\ttest(\"rollsCritHits\")\n\tcheck(true, \"x\")\n",
        "Camel",
    )
    .unwrap();
    assert!(suite.contains("fn rolls_crit_hits()"), "{suite}");
}

/// Static functions take no receiver and instance ones `&mut self`; static vars aren't fields;
/// float constants keep a valid literal (`0.5`, `1e3`) and whole numbers stay `i64`.
#[test]
fn scaffold_module_receivers_statics_and_float_constants() {
    let maps = concordia_translate::maps::Maps::builtin().unwrap();
    let source = "class_name Gauge\nextends Node\n\
                  const RATE = 0.5\nconst BIG = 1e3\nconst COUNT = 2\n\
                  static var made := 0\nvar level: float = 0.0\n\
                  static func create() -> int:\n\treturn 1\n\
                  func fill(amount: float) -> void:\n\tlevel += amount\n";
    let s = concordia_translate::gdscript::structure(source, &maps.api).unwrap();
    let text = scaffold::module(&s, "res://scripts/gauge.gd").unwrap();
    syn::parse_file(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    for want in [
        "pub const RATE: f64 = 0.5;",
        "pub const BIG: f64 = 1e3;",
        "pub const COUNT: i64 = 2;",
        "pub fn create() -> i64",
        "pub fn fill(&mut self, amount: f64)",
        "pub level: f64,",
    ] {
        assert!(text.contains(want), "{want}\n{text}");
    }
    assert!(
        !text.contains("pub made:"),
        "a static var is not a field\n{text}"
    );
}

/// A suite split into `_test_*` helpers (M21 21.34 regression): every helper's labels are
/// scaffolded, in `_run` call order, each with the set-up its callers ran before calling it;
/// a helper called twice counts once, and labels outside the call graph still count.
#[test]
fn suites_split_into_helpers_scaffold_every_label_in_call_order() {
    let source = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/suites/split_suite.gd"),
    )
    .unwrap();
    let groups = concordia_translate::gdscript::suite_groups(&source).unwrap();
    let labels: Vec<&str> = groups.groups.iter().map(|g| g.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "lantern starts unlit",
            "fuel burns down",
            "empty fuel puts it out",
            "wick trims shorter",
            "a burnt wick stays burnt",
            "lantern can be dropped",
            "labels outside the call graph still count",
        ]
    );
    let setup = |label: &str| {
        groups
            .groups
            .iter()
            .find(|g| g.label == label)
            .unwrap()
            .setup
            .iter()
            .map(|l| l.trim().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(setup("fuel burns down"), ["var lantern := Lantern.new()"]);
    assert_eq!(
        setup("a burnt wick stays burnt"),
        ["var lantern := Lantern.new()", "var wick := 3"]
    );
    assert!(setup("labels outside the call graph still count").is_empty());
    let fuel = groups
        .groups
        .iter()
        .find(|g| g.label == "fuel burns down")
        .unwrap();
    assert_eq!(fuel.lines.len(), 3, "{:?}", fuel.lines);
    assert!(
        groups
            .groups
            .iter()
            .all(|g| !g.lines.iter().any(|l| l.contains("_test_"))),
        "helper calls are expanded, not copied"
    );

    let text = scaffold::suite(&source, "Lantern").unwrap();
    let fns = functions(&text);
    assert_eq!(fns.len(), 7, "{text}");
    assert!(fns.iter().all(|(_, _, last)| last == "todo"), "{text}");
}

/// Helpers that call each other in a cycle are still walked once each.
#[test]
fn suites_with_recursive_helpers_end() {
    let src = "extends Node\nfunc _a() -> void:\n\ttest(\"a\")\n\t_b()\nfunc _b() -> void:\n\ttest(\"b\")\n\t_a()\n\t_b()\n";
    let groups = concordia_translate::gdscript::suite_groups(src).unwrap();
    let labels: Vec<&str> = groups.groups.iter().map(|g| g.label.as_str()).collect();
    assert_eq!(labels, ["a", "b"]);
}
