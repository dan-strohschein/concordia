//! Pinning an open scene's cameras post-off (M16 16.8, ADR-0345): tests that compare radiometry
//! against references (path-traced or blessed) render showcase scenes as they did before the
//! defaults turned bloom and auto-exposure on, without changing the scene files.

use serde_json::{Value, json};

/// Every camera of the open scene set to `Camera::post_off` of itself, through `call` (an Engine
/// API call: method and params); the cameras' other settings are kept.
pub fn pin_cameras(
    mut call: impl FnMut(&str, Value) -> Result<Value, String>,
) -> Result<(), String> {
    let rows = call("query.run", json!({"with": ["Camera"], "limit": 1000}))?;
    let ids: Vec<Value> = rows["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| row["id"].clone())
        .collect();
    for id in ids {
        let got = call(
            "component.get",
            json!({"entity": id, "component": "Camera"}),
        )?;
        let camera: concordia_render::Camera =
            serde_json::from_value(got["value"].clone()).map_err(|e| format!("Camera: {e}"))?;
        let value = serde_json::to_value(camera.post_off()).map_err(|e| e.to_string())?;
        call(
            "component.set",
            json!({"entity": id, "component": "Camera", "value": value}),
        )?;
    }
    Ok(())
}

/// A code-built camera's `entity.spawn` JSON pinned post-off (its fields kept, the rest the
/// defaults), so a golden of a code-built scene renders as before the flip.
pub fn post_off(camera: Value) -> Value {
    let parsed: concordia_render::Camera =
        serde_json::from_value(camera).expect("a valid Camera value");
    serde_json::to_value(parsed.post_off()).expect("a Camera serializes")
}

#[cfg(test)]
mod tests {
    use super::{pin_cameras, post_off};
    use concordia_render::{Camera, ExposureMode};
    use serde_json::{Value, json};

    /// The camera a `component.set` wrote, parsed.
    fn written(value: &Value) -> Camera {
        serde_json::from_value(value.clone()).expect("a Camera value")
    }

    #[test]
    fn pin_cameras_sets_each_camera_post_off() {
        let mut set = Vec::new();
        pin_cameras(|method, params| match method {
            "query.run" => Ok(json!({"rows": [{"id": "a"}, {"id": "b"}]})),
            "component.get" => Ok(json!({"value": Camera {
                exposure_ev100: 4.0,
                ..Camera::default()
            }})),
            "component.set" => {
                set.push(params);
                Ok(Value::Null)
            }
            other => Err(format!("unexpected {other}")),
        })
        .unwrap();
        assert_eq!(set.len(), 2, "{set:?}");
        for params in &set {
            let camera = written(&params["value"]);
            assert_eq!(camera.bloom.intensity, 0.0, "{params}");
            assert_eq!(camera.exposure.mode, ExposureMode::Manual, "{params}");
            assert_eq!(camera.exposure_ev100, 4.0, "the rest kept");
        }
    }

    #[test]
    fn post_off_pins_a_spawned_camera() {
        let camera = written(&post_off(json!({"exposure_ev100": 6.0})));
        assert_eq!(
            camera,
            Camera {
                exposure_ev100: 6.0,
                ..Camera::default()
            }
            .post_off()
        );
        assert!(!camera.bloom.is_on());
        assert_eq!(camera.exposure.mode, ExposureMode::Manual);
    }
}
