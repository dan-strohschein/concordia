//! The project-level plugin operations under `concordia plugin` (M6 6.6a): `[plugins]` edits that
//! keep the author's formatting, grant arguments, scope arithmetic and approval times.

use concordia_evolve::{
    Capability, GitRev, PluginEntry, PluginId, PluginSource, Scope, parse_grant, project_relative,
    rfc3339_utc, with_plugin, without_plugin,
};

const TOML: &str = "# My game.\n[project]\nname = \"demo\"   # spaced\n\n[render]\n# keep me\n";

fn id(text: &str) -> PluginId {
    PluginId::new(text).unwrap()
}

fn only(items: &[&str]) -> Scope {
    Scope::Only(items.iter().map(|s| (*s).to_owned()).collect())
}

#[test]
fn plugins_edit_keeps_comments_and_layout() {
    let entry = PluginEntry::new(PluginSource::Path("plugins/hello".into()));
    let added = with_plugin(TOML, &id("acme.hello"), &entry).unwrap();
    assert!(added.starts_with(TOML), "{added}");
    assert!(
        added.ends_with("\n[plugins]\n\"acme.hello\" = { path = \"plugins/hello\" }\n"),
        "{added}"
    );
    let git = PluginEntry {
        enabled: false,
        license_override: Some("internal tool".into()),
        ..PluginEntry::new(PluginSource::Git {
            url: "https://example.com/base.git".into(),
            rev: GitRev::new(&"a".repeat(40)).unwrap(),
        })
    };
    let both = with_plugin(&added, &id("acme.base"), &git).unwrap();
    assert!(
        both.contains(&format!(
            "\"acme.base\" = {{ git = \"https://example.com/base.git\", rev = \"{}\", enabled = false, license_override = \"internal tool\" }}",
            "a".repeat(40)
        )),
        "{both}"
    );
    let removed = without_plugin(&both, &id("acme.base")).unwrap();
    assert_eq!(removed, added);
    assert_eq!(without_plugin(&removed, &id("acme.hello")).unwrap(), TOML);
}

#[test]
fn plugins_edit_replaces_an_entry_in_place() {
    let text = "[plugins]\n\"acme.a\" = { path = \"a\" } # first\n\"acme.b\" = { path = \"b\" }\n";
    let entry = PluginEntry::new(PluginSource::Path("plugins/a2".into()));
    let replaced = with_plugin(text, &id("acme.a"), &entry).unwrap();
    assert_eq!(
        replaced,
        "[plugins]\n\"acme.a\" = { path = \"plugins/a2\" } # first\n\"acme.b\" = { path = \"b\" }\n"
    );
    assert!(with_plugin("[plugins\n", &id("acme.a"), &entry).is_err());
    assert!(without_plugin(text, &id("acme.zzz")).is_err());
}

#[test]
fn parse_grant_reads_capability_and_scope() {
    assert_eq!(
        parse_grant("api.read").unwrap(),
        (Capability::ApiRead, None)
    );
    assert_eq!(
        parse_grant("api.read=true").unwrap(),
        (Capability::ApiRead, Some(Scope::All))
    );
    assert_eq!(
        parse_grant("fs.read=assets/,data/maps").unwrap(),
        (Capability::FsRead, Some(only(&["assets", "data/maps"]))),
        "a trailing / is the directory itself"
    );
    assert_eq!(
        parse_grant("api.mutate=scene.*").unwrap(),
        (Capability::ApiMutate, Some(only(&["scene.*"])))
    );
    let typo = parse_grant("fs.reed=assets").unwrap_err().to_string();
    assert!(typo.contains("fs.read"), "{typo}");
    assert!(
        parse_grant("fs.read=").is_err(),
        "an empty scope grants nothing"
    );
    assert!(parse_grant("fs.read=../up").is_err());
    assert!(parse_grant("api.read=Scene.Get").is_err());
}

#[test]
fn scope_union_and_without() {
    let a = only(&["assets"]);
    let b = only(&["data", "assets"]);
    assert_eq!(a.union(&b), only(&["assets", "data"]));
    assert_eq!(a.union(&Scope::All), Scope::All);
    assert_eq!(Scope::All.union(&a), Scope::All);
    assert_eq!(b.without(&a), Some(only(&["data"])));
    assert_eq!(a.without(&a), None);
    assert_eq!(a.without(&Scope::All), None);
    assert_eq!(
        Scope::All.without(&a),
        Some(Scope::All),
        "true minus a list stays true"
    );
}

#[test]
fn rfc3339_utc_formats_known_instants() {
    assert_eq!(rfc3339_utc(0), "1970-01-01T00:00:00Z");
    assert_eq!(rfc3339_utc(951_782_400), "2000-02-29T00:00:00Z");
    assert_eq!(rfc3339_utc(1_796_472_000), "2026-12-05T12:00:00Z");
    assert_eq!(rfc3339_utc(4_102_444_799), "2099-12-31T23:59:59Z");
}

#[test]
fn project_relative_paths_use_slashes_and_dotdot() {
    let root = std::path::Path::new("/w/game");
    assert_eq!(
        project_relative(root, std::path::Path::new("/w/game/plugins/a")).unwrap(),
        "plugins/a"
    );
    assert_eq!(
        project_relative(root, std::path::Path::new("/w/shared/b")).unwrap(),
        "../shared/b"
    );
    assert!(
        project_relative(root, root).is_err(),
        "the project itself is not a plugin"
    );
}

#[test]
fn parse_grant_drops_the_trailing_slash_for_fs_write_too() {
    assert_eq!(
        parse_grant("fs.write=out/").unwrap(),
        (Capability::FsWrite, Some(only(&["out"])))
    );
    assert_eq!(
        parse_grant("assets.import=obj/").unwrap(),
        (Capability::AssetsImport, Some(only(&["obj/"]))),
        "only directories lose it"
    );
}

#[test]
fn plugins_edit_writes_exact_bytes() {
    let plain = "[project]\nname = \"demo\"\n";
    let entry = PluginEntry {
        enabled: false,
        ..PluginEntry::new(PluginSource::Path("plugins/hello".into()))
    };
    assert_eq!(
        with_plugin(plain, &id("acme.hello"), &entry).unwrap(),
        "[project]\nname = \"demo\"\n\n[plugins]\n\"acme.hello\" = { path = \"plugins/hello\", enabled = false }\n",
        "a blank line separates the new [plugins], and the inline table has canonical spacing"
    );
    assert_eq!(
        with_plugin(TOML, &id("acme.hello"), &entry).unwrap(),
        format!(
            "{TOML}\n[plugins]\n\"acme.hello\" = {{ path = \"plugins/hello\", enabled = false }}\n"
        ),
        "trailing comments stay above the blank line"
    );
}
