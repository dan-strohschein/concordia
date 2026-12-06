//! Gate benchmark guest (shape A): `bench` calls `api-invoke` N times ("N method").
use evolve_s1_sdk_a::*;

struct Bench;

impl Plugin for Bench {
    fn describe() -> PluginDesc {
        PluginDesc {
            id: "bench".into(),
            version: "0.1.0".into(),
            components: vec![],
            processors: vec![],
            methods: vec![],
            importers: vec![],
            generators: vec![],
        }
    }

    fn call_method(_name: String, json: String) -> Result<String, String> {
        let (n, method) = json.split_once(' ').ok_or("expected `N method`")?;
        let n: u32 = n.parse().map_err(|_| "bad N")?;
        let mut last = Ok(String::new());
        for _ in 0..n {
            last = api_invoke(method, "{}");
        }
        last
    }
}

export_plugin!(Bench);
