//! Version checks and dependency resolution (M6 6.1).

use concordia_evolve::{
    EVOLVE_API_VERSION, Environment, PluginId, PluginManifest, ResolveError, check_compat, resolve,
};
use semver::Version;

fn manifest_with(
    id: &str,
    version: &str,
    ranges: (&str, &str),
    deps: &[(&str, &str)],
) -> PluginManifest {
    let mut text = format!(
        "[plugin]\nid = \"{id}\"\nversion = \"{version}\"\nconcordia = \"{}\"\n\
         evolve_api = \"{}\"\nlicense = \"MIT\"\ndescription = \"test\"\n\n[dependencies]\n",
        ranges.0, ranges.1
    );
    for (dep, req) in deps {
        text.push_str(&format!("\"{dep}\" = \"{req}\"\n"));
    }
    PluginManifest::parse(&text).unwrap()
}

fn manifest(id: &str, version: &str, deps: &[(&str, &str)]) -> PluginManifest {
    manifest_with(id, version, ("*", "^0.1"), deps)
}

fn env() -> Environment {
    Environment::new(Version::new(1, 4, 0), EVOLVE_API_VERSION)
}

fn ids(order: &[PluginId]) -> Vec<&str> {
    order.iter().map(PluginId::as_str).collect()
}

#[test]
fn engine_and_api_version_ranges_are_checked() {
    assert_eq!(EVOLVE_API_VERSION, Version::new(0, 1, 0));
    assert!(
        check_compat(
            &manifest_with("acme.ok", "1.0.0", (">=1.2, <2", "^0.1"), &[]),
            &env()
        )
        .is_ok()
    );

    let err = check_compat(
        &manifest_with("acme.new", "1.0.0", (">=2", "^0.1"), &[]),
        &env(),
    )
    .unwrap_err();
    assert!(matches!(err, ResolveError::EngineVersion { .. }), "{err:?}");
    let message = err.to_string();
    for needle in ["acme.new", ">=2", "1.4.0"] {
        assert!(message.contains(needle), "{needle}: {message}");
    }

    let err = check_compat(
        &manifest_with("acme.api", "1.0.0", ("*", "^0.2"), &[]),
        &env(),
    )
    .unwrap_err();
    assert!(
        matches!(err, ResolveError::EvolveApiVersion { .. }),
        "{err:?}"
    );
    let message = err.to_string();
    for needle in ["acme.api", "^0.2", "0.1.0"] {
        assert!(message.contains(needle), "{needle}: {message}");
    }

    // resolve applies the same checks.
    let err = resolve(
        &[manifest_with("acme.api", "1.0.0", ("*", "^0.2"), &[])],
        &env(),
    )
    .unwrap_err();
    assert!(
        matches!(err, ResolveError::EvolveApiVersion { .. }),
        "{err:?}"
    );
    // The running engine's version is the default environment.
    assert_eq!(
        Environment::current().engine().to_string(),
        env!("CARGO_PKG_VERSION")
    );
}

#[test]
fn dependencies_resolve_in_topological_order() {
    let plugins = vec![
        manifest("acme.z", "1.0.0", &[]),
        manifest("acme.d", "1.0.0", &[("acme.b", "^1"), ("acme.c", "^1")]),
        manifest("acme.c", "1.1.0", &[("acme.a", "^1")]),
        manifest("acme.b", "1.0.0", &[("acme.a", ">=1.0, <1.5")]),
        manifest("acme.a", "1.2.3", &[]),
    ];
    let resolution = resolve(&plugins, &env()).unwrap();
    assert_eq!(
        ids(resolution.order()),
        ["acme.a", "acme.b", "acme.c", "acme.d", "acme.z"]
    );
    let mut reversed = plugins.clone();
    reversed.reverse();
    assert_eq!(
        resolve(&reversed, &env()).unwrap().order(),
        resolution.order(),
        "the order must not depend on the input order"
    );
    let d = PluginId::new("acme.d").unwrap();
    let deps = resolution.dependencies(&d).unwrap();
    let versions: Vec<(&str, String)> = deps
        .iter()
        .map(|(id, v)| (id.as_str(), v.to_string()))
        .collect();
    assert_eq!(
        versions,
        [
            ("acme.b", "1.0.0".to_owned()),
            ("acme.c", "1.1.0".to_owned())
        ]
    );

    let err = resolve(
        &[
            manifest("acme.a", "1.0.0", &[]),
            manifest("acme.a", "1.1.0", &[]),
        ],
        &env(),
    )
    .unwrap_err();
    assert!(err.to_string().contains("acme.a"), "{err}");
}

#[test]
fn dependency_cycle_is_reported_with_the_cycle_path() {
    let plugins = vec![
        manifest("acme.d", "1.0.0", &[("acme.a", "*")]),
        manifest("acme.c", "1.0.0", &[("acme.a", "*")]),
        manifest("acme.b", "1.0.0", &[("acme.c", "*")]),
        manifest("acme.a", "1.0.0", &[("acme.b", "*")]),
    ];
    let err = resolve(&plugins, &env()).unwrap_err();
    match &err {
        ResolveError::Cycle { path } => {
            assert_eq!(ids(path), ["acme.a", "acme.b", "acme.c", "acme.a"])
        }
        other => panic!("expected a cycle, got {other:?}"),
    }
    assert!(
        err.to_string()
            .contains("acme.a → acme.b → acme.c → acme.a"),
        "{err}"
    );
}

#[test]
fn conflicting_versions_name_both_requirers() {
    let plugins = vec![
        manifest("acme.lib", "2.0.0", &[]),
        manifest("acme.x", "1.0.0", &[("acme.lib", "^1")]),
        manifest("acme.y", "1.0.0", &[("acme.lib", "^2")]),
    ];
    let err = resolve(&plugins, &env()).unwrap_err();
    assert!(matches!(err, ResolveError::Conflict { .. }), "{err:?}");
    let message = err.to_string();
    for needle in ["acme.lib", "2.0.0", "acme.x", "^1", "acme.y", "^2"] {
        assert!(message.contains(needle), "{needle}: {message}");
    }

    let lone = vec![
        manifest("acme.lib", "2.0.0", &[]),
        manifest("acme.x", "1.0.0", &[("acme.lib", "^1")]),
    ];
    let err = resolve(&lone, &env()).unwrap_err();
    assert!(matches!(err, ResolveError::Unsatisfied { .. }), "{err:?}");
    let message = err.to_string();
    for needle in ["acme.lib", "2.0.0", "acme.x", "^1"] {
        assert!(message.contains(needle), "{needle}: {message}");
    }
}

#[test]
fn missing_dependency_suggests_plugin_add() {
    let err = resolve(
        &[manifest("acme.x", "1.0.0", &[("acme.gone", "^1")])],
        &env(),
    )
    .unwrap_err();
    assert!(matches!(err, ResolveError::Missing { .. }), "{err:?}");
    let message = err.to_string();
    for needle in ["acme.x", "acme.gone", "concordia plugin add"] {
        assert!(message.contains(needle), "{needle}: {message}");
    }
}

// --- Coverage for paths the mutation review found unreached (6.1 follow-up). ---

#[test]
fn cycle_path_skips_a_stuck_plugin_outside_the_cycle() {
    // acme.a is stuck (it needs the cycle) but is not on it; the cycle rotates to acme.c.
    let plugins = vec![
        manifest("acme.a", "1.0.0", &[("acme.d", "*")]),
        manifest("acme.d", "1.0.0", &[("acme.c", "*")]),
        manifest("acme.c", "1.0.0", &[("acme.d", "*")]),
        manifest("acme.z", "1.0.0", &[("acme.a", "*")]),
    ];
    match resolve(&plugins, &env()).unwrap_err() {
        ResolveError::Cycle { path } => assert_eq!(ids(&path), ["acme.c", "acme.d", "acme.c"]),
        other => panic!("expected a cycle, got {other:?}"),
    }
}

#[test]
fn conflict_message_names_the_satisfied_requirer_first() {
    let plugins = vec![
        manifest("acme.lib", "2.0.0", &[]),
        manifest("acme.x", "1.0.0", &[("acme.lib", "^1")]),
        manifest("acme.y", "1.0.0", &[("acme.lib", "^2")]),
        manifest("acme.w", "1.0.0", &[("acme.lib", ">=2")]),
    ];
    let err = resolve(&plugins, &env()).unwrap_err();
    assert_eq!(
        err.to_string(),
        "acme.lib 2.0.0 satisfies acme.w (>=2) but not acme.x (^1); the requirements conflict, \
         so align acme.x and acme.w on one acme.lib version"
    );
}

#[test]
fn api_version_mismatch_fails_before_load() {
    // One version: the API crate plugins link defines it, the model re-exports it.
    assert_eq!(EVOLVE_API_VERSION, concordia_evolve_api::EVOLVE_API_VERSION);
    let built = concordia_evolve_api::PluginDesc::new(PluginId::new("acme.api").unwrap());
    assert_eq!(built.evolve_api, EVOLVE_API_VERSION);

    // A plugin requiring another API is refused by resolution, before any code loads.
    let next = format!(
        "^{}.{}",
        EVOLVE_API_VERSION.major,
        EVOLVE_API_VERSION.minor + 1
    );
    let manifest = manifest_with("acme.api", "1.0.0", ("*", &next), &[]);
    let err = check_compat(&manifest, &Environment::current()).unwrap_err();
    assert!(
        matches!(err, ResolveError::EvolveApiVersion { .. }),
        "{err:?}"
    );
    assert!(err.to_string().contains(&next), "{err}");
    let err = resolve(&[manifest], &Environment::current()).unwrap_err();
    assert!(
        matches!(err, ResolveError::EvolveApiVersion { .. }),
        "{err:?}"
    );
}
