//! MTL materials → the shared model material values: `Kd`·`d` is the base color, `Ns` the
//! roughness, `Ke` the emission; `map_Kd`, `map_Bump`/`bump` and `map_Ke` their textures.

use std::collections::BTreeMap;

use concordia_import_model::{MaterialValues, TextureFile};

/// The materials (same order as tobj's) and the distinct texture files they use.
pub(crate) fn values(materials: &[tobj::Material]) -> (Vec<MaterialValues>, Vec<TextureFile>) {
    let mut files = Files::default();
    let values = materials.iter().map(|m| material(m, &mut files)).collect();
    (values, files.list)
}

/// The texture files `materials` read, relative to the OBJ's folder, in order of first use.
pub(crate) fn texture_names(materials: &[tobj::Material]) -> Vec<String> {
    let (_, files) = values(materials);
    files.into_iter().map(|f| f.relative_filename).collect()
}

/// Texture files in order of first use, deduplicated by path.
#[derive(Default)]
struct Files {
    list: Vec<TextureFile>,
    index: BTreeMap<String, usize>,
}

impl Files {
    /// The index of the file a texture statement names (`None` when it names none).
    fn of(&mut self, statement: Option<&str>) -> Option<usize> {
        let path = texture_path(statement?)?;
        let next = self.list.len();
        let index = *self.index.entry(path.clone()).or_insert(next);
        if index == next {
            self.list.push(TextureFile {
                relative_filename: path,
                content: Vec::new(),
            });
        }
        Some(index)
    }
}

fn material(m: &tobj::Material, files: &mut Files) -> MaterialValues {
    let [r, g, b] = m.diffuse.unwrap_or([1.0; 3]);
    let emissive = m.emissive.unwrap_or([0.0; 3]);
    let emissive_texture = files.of(m.unknown_param.get("map_Ke").map(String::as_str));
    MaterialValues {
        name: m.name.clone(),
        base_color: [r, g, b, m.dissolve.unwrap_or(1.0)],
        metallic: 0.0,
        roughness: m.shininess.map_or(f32::NAN, roughness),
        emissive,
        emissive_strength: 1.0,
        base_color_texture: files.of(m.diffuse_texture.as_deref()),
        normal_texture: files.of(m.normal_texture.as_deref()),
        emissive_texture,
    }
}

/// Blinn-Phong exponent → GGX roughness, `sqrt(2 / (Ns + 2))` (NaN, i.e. the default, when
/// `Ns` is negative or not finite).
fn roughness(ns: f32) -> f32 {
    match ns.is_finite() && ns >= 0.0 {
        true => (2.0 / (ns + 2.0)).sqrt(),
        false => f32::NAN,
    }
}

/// The file a texture statement names: the whole text, or after `-option value...` flags its
/// last word (a path with spaces can't follow options).
fn texture_path(statement: &str) -> Option<String> {
    let statement = statement.trim();
    let path = match statement.starts_with('-') {
        true => statement.split_whitespace().last()?,
        false => statement,
    };
    (!path.is_empty() && !path.starts_with('-')).then(|| path.replace('\\', "/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texture_options_are_skipped() {
        assert_eq!(texture_path("a b.png").as_deref(), Some("a b.png"));
        assert_eq!(texture_path("-bm 1.0 n.png").as_deref(), Some("n.png"));
        assert_eq!(texture_path(r"tex\n.png").as_deref(), Some("tex/n.png"));
        assert_eq!(texture_path("-bm"), None);
        assert_eq!(texture_path("  "), None);
    }

    #[test]
    fn shininess_maps_to_roughness() {
        assert_eq!(roughness(0.0), 1.0);
        assert!((roughness(98.0) - 0.02f32.sqrt()).abs() < 1e-6);
        assert!(roughness(-1.0).is_nan() && roughness(f32::INFINITY).is_nan());
    }

    #[test]
    fn files_are_shared_by_path() {
        let red = tobj::Material {
            name: "Red".into(),
            diffuse_texture: Some("c.png".into()),
            normal_texture: Some("-bm 2 n.png".into()),
            ..Default::default()
        };
        let blue = tobj::Material {
            name: "Blue".into(),
            diffuse_texture: Some("n.png".into()),
            ..Default::default()
        };
        let (values, files) = values(&[red, blue]);
        let paths: Vec<&str> = files.iter().map(|f| f.relative_filename.as_str()).collect();
        assert_eq!(paths, ["c.png", "n.png"]);
        assert_eq!(values[0].base_color_texture, Some(0));
        assert_eq!(values[0].normal_texture, Some(1));
        assert_eq!(values[1].base_color_texture, Some(1));
        assert_eq!(values[1].base_color, [1.0; 4]);
    }
}
