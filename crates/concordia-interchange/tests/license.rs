//! The licence report (M5 5.13, ADR-0125): it informs and never decides. The schema holds no
//! verdict, declarations show over evidence without hiding it, and caches are read only when
//! the user opts in.

mod common;

use std::sync::Arc;

use concordia_api::{Engine, EngineConfig};
use concordia_interchange::license::*;
use concordia_interchange::{IxAsset, IxAssetKind, IxId};
use serde_json::{Value, json};

/// Words that would make a field or variant a verdict.
const VERDICT_WORDS: [&str; 15] = [
    "allow",
    "allowed",
    "permit",
    "permitted",
    "legal",
    "illegal",
    "forbid",
    "forbidden",
    "ok",
    "verdict",
    "compliant",
    "compliance",
    "approved",
    "cleared",
    "safe",
];

/// Splits `snake_case` and `CamelCase` names into lowercase words.
fn words(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    for c in name.chars() {
        if c == '_' || c == '-' || c == ' ' {
            out.push(std::mem::take(&mut word));
        } else if c.is_uppercase() && !word.is_empty() {
            out.push(std::mem::take(&mut word));
            word.push(c.to_ascii_lowercase());
        } else {
            word.push(c.to_ascii_lowercase());
        }
    }
    out.push(word);
    out.retain(|w| !w.is_empty());
    out
}

/// Every name a schema gives: properties, definitions, enum values and constants; and every type.
fn names_and_types(schema: &Value, names: &mut Vec<String>, types: &mut Vec<String>) {
    match schema {
        Value::Object(map) => {
            for (key, value) in map {
                match key.as_str() {
                    "properties" | "$defs" | "definitions" => {
                        if let Value::Object(props) = value {
                            names.extend(props.keys().cloned());
                        }
                    }
                    "enum" => {
                        if let Value::Array(vs) = value {
                            names.extend(vs.iter().filter_map(|v| v.as_str().map(str::to_owned)));
                        }
                    }
                    "const" => names.extend(value.as_str().map(str::to_owned)),
                    "required" => {
                        if let Value::Array(vs) = value {
                            names.extend(vs.iter().filter_map(|v| v.as_str().map(str::to_owned)));
                        }
                    }
                    "type" => match value {
                        Value::String(t) => types.push(t.clone()),
                        Value::Array(ts) => {
                            types.extend(ts.iter().filter_map(|t| t.as_str().map(str::to_owned)))
                        }
                        _ => {}
                    },
                    // Descriptions are prose for people ("not legal advice"), not fields.
                    "description" | "title" => continue,
                    _ => {}
                }
                names_and_types(value, names, types);
            }
        }
        Value::Array(items) => items.iter().for_each(|v| names_and_types(v, names, types)),
        _ => {}
    }
}

#[test]
fn license_report_schema_has_no_verdict_fields() {
    let api = concordia_api::MethodInfo::of::<concordia_interchange::ImportLicenses>();
    let mut schemas = license_schemas().to_vec();
    schemas.push(concordia_api::result_schema(&api));
    let (mut names, mut types) = (Vec::new(), Vec::new());
    for schema in &schemas {
        names_and_types(schema, &mut names, &mut types);
    }
    for seen in [
        "evidence",
        "confidence",
        "suggests",
        "questions",
        "UserDeclared",
        "High",
    ] {
        assert!(
            names.iter().any(|n| n == seen),
            "the walk sees {seen}: {names:?}"
        );
    }
    for name in &names {
        let hit = words(name)
            .into_iter()
            .find(|w| VERDICT_WORDS.contains(&w.as_str()));
        assert!(hit.is_none(), "{name:?} reads as a verdict ({hit:?})");
    }
    assert!(
        !types.iter().any(|t| t == "boolean"),
        "no yes/no field anywhere: {types:?}"
    );
    // The checker itself catches verdicts.
    let bad = json!({"properties": {"is_allowed": {"type": "boolean"}, "Permitted": {}}});
    let (mut names, mut types) = (Vec::new(), Vec::new());
    names_and_types(&bad, &mut names, &mut types);
    assert!(words("is_allowed").contains(&"allowed".to_owned()));
    assert!(words("LegalStatus").contains(&"legal".to_owned()));
    assert_eq!(types, ["boolean"]);
}

#[test]
fn implications_are_questions_and_links_that_say_not_legal_advice() {
    let table = Implications::standard().unwrap();
    assert!(
        table.notice.contains("not legal advice"),
        "{}",
        table.notice
    );
    for family in LicenseOrigin::FAMILIES {
        let entry = table
            .family(family)
            .unwrap_or_else(|| panic!("{family} has questions"));
        assert!(entry.notice.starts_with("Not legal advice"), "{family}");
        assert!(!entry.questions.is_empty(), "{family}");
        for q in &entry.questions {
            assert!(q.ends_with('?'), "{family}: {q:?} is a question");
        }
        for l in &entry.links {
            assert!(l.url.starts_with("https://"), "{family}: {}", l.url);
        }
    }
    // A table that states an outcome instead of asking is refused.
    let statement = IMPLICATIONS_RON.replacen(
        "Does the licence you declared cover use in another engine and in the product you ship?",
        "You may use it anywhere.",
        1,
    );
    assert_ne!(statement, IMPLICATIONS_RON);
    let err = Implications::parse(&statement).unwrap_err();
    assert!(err.to_string().contains("not a question"), "{err}");
    let no_notice = IMPLICATIONS_RON.replacen("Not legal advice: no evidence", "No evidence", 1);
    assert!(Implications::parse(&no_notice).is_err());
}

fn evidence(kind: EvidenceKind, confidence: Confidence, suggests: LicenseOrigin) -> Evidence {
    Evidence {
        kind,
        detail: format!("{kind:?} found"),
        confidence,
        suggests,
    }
}

fn finding(subject: &str, evidence: Evidence) -> LicenseFinding {
    LicenseFinding {
        subject: subject.into(),
        evidence,
    }
}

fn asset(id: &str, path: &str) -> IxAsset {
    IxAsset {
        id: IxId::new(id),
        path: path.into(),
        kind: IxAssetKind::Image,
        generate_lods: None,
        generate_uv1: None,
        sample_rate: None,
    }
}

fn subject(assets: &[IxAsset]) -> LicenseSubject<'_> {
    LicenseSubject {
        importer: "godot",
        source: "Godot 4.7.2",
        assets,
    }
}

fn addon() -> LicenseOrigin {
    LicenseOrigin::GodotAddon {
        name: "trees".into(),
        license_file: Some("res://addons/trees/LICENSE".into()),
    }
}

#[test]
fn user_declaration_overrides_display_but_keeps_evidence() {
    let findings = vec![
        finding(
            "godot:res://addons/trees/",
            evidence(EvidenceKind::FolderName, Confidence::Low, addon()),
        ),
        finding(
            "godot:res://addons/trees/",
            evidence(EvidenceKind::LicenseFile, Confidence::Medium, addon()),
        ),
    ];
    let declarations = LicenseDeclarations::parse(
        "[[declare]]\npath = \"res://addons/trees/\"\nlicense = \"CC0-1.0\"\nnote = \"from my own drive\"\n",
    )
    .unwrap();
    let report = build_report(subject(&[]), findings.clone(), &declarations).unwrap();
    assert_eq!(report.entries.len(), 1, "{report:#?}");
    let e = &report.entries[0];
    assert_eq!(e.asset, "godot:res://addons/trees/");
    assert_eq!(
        e.origin,
        LicenseOrigin::UserDeclared {
            license: "CC0-1.0".into()
        },
        "the declaration is what's shown"
    );
    let kinds: Vec<EvidenceKind> = e.evidence.iter().map(|e| e.kind).collect();
    assert_eq!(
        kinds,
        [
            EvidenceKind::UserDeclaration,
            EvidenceKind::LicenseFile,
            EvidenceKind::FolderName
        ],
        "every fact is kept, strongest first"
    );
    assert_eq!(
        e.evidence[0].confidence,
        Confidence::High,
        "the user's own statement"
    );
    assert!(e.evidence[0].detail.contains("not checked"), "{e:#?}");
    assert!(e.evidence[0].detail.contains("from my own drive"), "{e:#?}");
    assert_eq!(e.implications, ["user_declared", "godot_addon"]);
    // Without it, the strongest evidence is shown.
    let plain = build_report(subject(&[]), findings, &LicenseDeclarations::default()).unwrap();
    assert_eq!(plain.entries[0].origin, addon());
    assert_eq!(plain.entries[0].implications, ["godot_addon"]);
    // A declaration nothing else names is listed on its own, never dropped.
    let alone = LicenseDeclarations::parse(
        "[[declare]]\npath = \"/Game/Bought/\"\nlicense = \"Fab Standard License\"\n",
    )
    .unwrap();
    let report = build_report(subject(&[]), Vec::new(), &alone).unwrap();
    assert_eq!(report.entries.len(), 1);
    assert_eq!(report.entries[0].asset, "/Game/Bought/");
}

#[test]
fn assets_without_evidence_are_listed_unknown_and_folders_cover_their_files() {
    let assets = [
        asset("godot:res://addons/trees/bark.png", "addons/trees/bark.png"),
        asset("godot:res://textures/rock.png", "textures/rock.png"),
    ];
    let findings = vec![finding(
        "godot:res://addons/trees/",
        evidence(EvidenceKind::LicenseFile, Confidence::Medium, addon()),
    )];
    let report = build_report(subject(&assets), findings, &LicenseDeclarations::default()).unwrap();
    let listed: Vec<(&str, &str)> = report
        .entries
        .iter()
        .map(|e| (e.asset.as_str(), e.origin.family()))
        .collect();
    assert_eq!(
        listed,
        [
            ("godot:res://addons/trees/", "godot_addon"),
            ("godot:res://textures/rock.png", "unknown"),
        ]
    );
    assert_eq!(report.summary.entries, 2);
    assert_eq!(report.notice, Implications::standard().unwrap().notice);
    let keys: Vec<&str> = report.entries.iter().map(|e| e.key.as_str()).collect();
    assert!(keys.iter().all(|k| k.len() == 16), "{keys:?}");
    let again = build_report(
        subject(&assets),
        vec![finding(
            "godot:res://addons/trees/",
            evidence(EvidenceKind::LicenseFile, Confidence::Medium, addon()),
        )],
        &LicenseDeclarations::default(),
    )
    .unwrap();
    assert_eq!(again, report, "keys and order are stable");
    let md = to_markdown(&report, Implications::standard().unwrap());
    assert!(md.contains("not legal advice"), "{md}");
    assert!(md.contains("Content with no evidence"), "{md}");
    assert!(md.contains("### godot_addon"), "{md}");
}

#[test]
fn declarations_file_is_validated() {
    for bad in [
        "[[declare]]\npath = \"\"\nlicense = \"MIT\"\n",
        "[[declare]]\npath = \"a/\"\nlicense = \" \"\n",
        "[[declare]]\npath = \"a/\"\nlicense = \"MIT\"\nverdict = \"x\"\n",
        "fab_cache = \"\"\n",
        "fab_cache = \"  \"\n",
        "not toml at all [",
    ] {
        let err = LicenseDeclarations::parse(bad).unwrap_err();
        assert!(
            err.to_string().contains("import/licenses.toml"),
            "{bad:?}: {err}"
        );
    }
    let missing = tempfile::tempdir().unwrap();
    assert_eq!(
        LicenseDeclarations::load(missing.path()).unwrap(),
        LicenseDeclarations::default()
    );
}

#[test]
fn caches_are_offered_to_formats_only_on_opt_in() {
    let project = tempfile::tempdir().unwrap();
    let source = tempfile::tempdir().unwrap();
    let cache = project.path().join("cache");
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::create_dir_all(project.path().join("import")).unwrap();
    std::fs::write(
        project.path().join("import/licenses.toml"),
        "fab_cache = \"cache\"\n",
    )
    .unwrap();
    let recorder = Arc::new(common::Recorder::default());
    let mut config = EngineConfig::new(project.path());
    config.modules = vec![Arc::new(
        concordia_interchange::ImportModule::new().with_format(recorder.clone()),
    )];
    let mut engine = Engine::new(config).unwrap();
    let session = engine.open_session();
    let src = source.path().to_string_lossy().into_owned();
    let mut call = |params: Value| engine.call(session, "import.licenses", params);
    let report = call(json!({"format": "recorder", "source": src})).unwrap();
    assert_eq!(report["report"]["importer"], "recorder");
    call(json!({"format": "recorder", "source": src, "scan_fab_cache": true})).unwrap();
    let err = call(json!({"format": "recorder", "source": src, "fab_cache": "cache"})).unwrap_err();
    assert!(err.message.contains("scan_fab_cache"), "{err:?}");
    let err = call(json!({"format": "recorder", "source": src, "scan_fab_cache": true, "fab_cache": "nowhere"}))
        .unwrap_err();
    assert!(err.message.contains("not a folder"), "{err:?}");
    assert_eq!(
        *recorder.offered.lock().unwrap(),
        [None, Some(cache)],
        "configured but not opted in: no cache; opted in: the configured one"
    );
}

#[test]
fn findings_without_a_subject_are_refused_and_repeats_are_listed_once() {
    let blank = vec![finding(
        "  ",
        evidence(EvidenceKind::LicenseFile, Confidence::Medium, addon()),
    )];
    let err = build_report(subject(&[]), blank, &LicenseDeclarations::default()).unwrap_err();
    assert!(err.to_string().contains("no subject"), "{err}");
    let same = evidence(EvidenceKind::LicenseFile, Confidence::Medium, addon());
    let twice = vec![
        finding("godot:res://addons/trees/", same.clone()),
        finding("godot:res://addons/trees/", same),
    ];
    let report = build_report(subject(&[]), twice, &LicenseDeclarations::default()).unwrap();
    assert_eq!(report.entries[0].evidence.len(), 1, "{report:#?}");
}

#[test]
fn a_table_without_the_notices_every_family_or_https_links_is_refused() {
    let cases = [
        (
            IMPLICATIONS_RON.replacen(
                "It is not legal advice and decides nothing",
                "It decides nothing",
                1,
            ),
            "not legal advice",
        ),
        (
            IMPLICATIONS_RON.replacen("\"godot_asset_library\":", "\"godot_plugin\":", 1),
            "godot_asset_library",
        ),
        (
            IMPLICATIONS_RON.replacen(
                "url: \"https://spdx.org/licenses/\"",
                "url: \"http://spdx.org/licenses/\"",
                1,
            ),
            "https://",
        ),
    ];
    for (text, why) in cases {
        assert_ne!(text, IMPLICATIONS_RON, "the case edits the table: {why}");
        let err = Implications::parse(&text).unwrap_err();
        assert!(err.to_string().contains(why), "{why}: {err}");
    }
}

#[test]
fn markdown_has_a_section_per_entry_with_evidence_and_only_the_named_families_questions() {
    let assets = [asset("godot:res://textures/rock.png", "textures/rock.png")];
    let findings = vec![finding(
        "godot:res://addons/trees/",
        evidence(EvidenceKind::LicenseFile, Confidence::Medium, addon()),
    )];
    let report = build_report(subject(&assets), findings, &LicenseDeclarations::default()).unwrap();
    let md = to_markdown(&report, Implications::standard().unwrap());
    assert!(md.contains("\n## `godot:res://addons/trees/`\n"), "{md}");
    assert!(!md.contains("## `godot:res://textures/rock.png`"), "{md}");
    let unknown = md
        .split("## Content with no evidence")
        .nth(1)
        .expect("the no-evidence list");
    assert!(
        unknown.contains("- `godot:res://textures/rock.png`"),
        "{md}"
    );
    assert!(
        !unknown
            .split("## Questions")
            .next()
            .unwrap()
            .contains("addons/trees"),
        "{md}"
    );
    for named in ["### godot_addon", "### unknown"] {
        assert!(md.contains(named), "{named}: {md}");
    }
    for other in [
        "### fab_or_marketplace",
        "### user_declared",
        "### unreal_engine_content",
    ] {
        assert!(!md.contains(other), "{other} is not named: {md}");
    }
}
