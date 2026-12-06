//! A component built against an older shape-A world that lacks `generate` (missing-export demo).
#![allow(missing_docs)]
wit_bindgen::generate!({
    inline: r#"
        package concordia:evolve@0.1.0;
        interface types {
            record method-desc { name: string, schema: string }
            record plugin-desc { id: string, version: string, components: list<string>,
                methods: list<method-desc>, importers: list<string>, generators: list<string> }
        }
        world plugin {
            use types.{plugin-desc};
            export describe-plugin: func() -> plugin-desc;
        }
    "#,
    world: "plugin",
});

struct Partial;

impl Guest for Partial {
    fn describe_plugin() -> concordia::evolve::types::PluginDesc {
        concordia::evolve::types::PluginDesc {
            id: "partial".into(),
            version: "0.0.1".into(),
            components: vec![],
            methods: vec![],
            importers: vec![],
            generators: vec![],
        }
    }
}

export!(Partial);
