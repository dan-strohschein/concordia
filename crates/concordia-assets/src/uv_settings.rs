//! The sidecar's UV generation settings (`uvs`, `uv1`, `uv_resolution`; M15 15.2b, ADR-0321),
//! shared by the model importers and `asset.unwrap`.

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The sidecar's `uvs`: what an import does with `uv0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UvsMode {
    /// The source's UVs (zero-filled when it has none).
    #[default]
    Keep,
    /// Generated when the source has none.
    GenerateIfMissing,
    /// Always generated, replacing the source's (its tangents are recomputed).
    Regenerate,
}

/// The sidecar's `uv1`: what an import does with the second UV set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Uv1Mode {
    /// The source's second set, if any.
    #[default]
    Keep,
    /// A unique, non-overlapping set generated for every part.
    Generate,
}

/// The sidecar's `uv_resolution`: the atlas size padding is measured in (16..=16384).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UvResolution(u32);

impl UvResolution {
    /// The smallest and largest resolutions the unwrapper packs for.
    pub const RANGE: std::ops::RangeInclusive<u32> = 16..=16384;

    /// A resolution, refused outside [`Self::RANGE`] with an error naming the field.
    pub fn new(texels: u32) -> Result<Self, String> {
        match Self::RANGE.contains(&texels) {
            true => Ok(Self(texels)),
            false => Err(format!("uv_resolution {texels} is outside 16..=16384")),
        }
    }

    /// Texels per side.
    pub fn get(self) -> u32 {
        self.0
    }
}

impl Default for UvResolution {
    fn default() -> Self {
        Self(1024)
    }
}

impl UvsMode {
    /// Each mode by its sidecar spelling.
    pub const NAMES: [(&'static str, Self); 3] = [
        ("keep", Self::Keep),
        ("generate_if_missing", Self::GenerateIfMissing),
        ("regenerate", Self::Regenerate),
    ];

    /// The sidecar spelling.
    pub fn name(self) -> &'static str {
        name_of(&Self::NAMES, self)
    }
}

impl Uv1Mode {
    /// Each mode by its sidecar spelling.
    pub const NAMES: [(&'static str, Self); 2] =
        [("keep", Self::Keep), ("generate", Self::Generate)];

    /// The sidecar spelling.
    pub fn name(self) -> &'static str {
        name_of(&Self::NAMES, self)
    }
}

impl Serialize for UvsMode {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.name())
    }
}

impl Serialize for Uv1Mode {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.name())
    }
}

impl<'de> Deserialize<'de> for UvsMode {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        choice(d, "uvs", &Self::NAMES)
    }
}

impl<'de> Deserialize<'de> for Uv1Mode {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        choice(d, "uv1", &Self::NAMES)
    }
}

impl<'de> Deserialize<'de> for UvResolution {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(d)?;
        let texels = value
            .as_u64()
            .and_then(|t| u32::try_from(t).ok())
            .ok_or_else(|| {
                D::Error::custom(format!(
                    "uv_resolution must be a whole number of texels, not {value}"
                ))
            })?;
        Self::new(texels).map_err(D::Error::custom)
    }
}

/// One of `options` by its string name; anything else is an error naming `field`.
fn choice<'de, D: Deserializer<'de>, T: Copy>(
    d: D,
    field: &str,
    options: &[(&str, T)],
) -> Result<T, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    options
        .iter()
        .find(|(name, _)| value.as_str() == Some(name))
        .map(|(_, mode)| *mode)
        .ok_or_else(|| {
            let names: Vec<String> = options.iter().map(|(n, _)| format!("{n:?}")).collect();
            D::Error::custom(format!(
                "{field} must be {}, not {value}",
                names.join(" or ")
            ))
        })
}

/// The spelling of `mode` in `names` (every mode has one).
fn name_of<T: Copy + PartialEq>(names: &[(&'static str, T)], mode: T) -> &'static str {
    let found = names.iter().find(|(_, m)| *m == mode).map(|(n, _)| *n);
    debug_assert!(found.is_some(), "every mode is named");
    found.unwrap_or_default()
}

/// A change to an asset's UV settings (`asset.unwrap`); `None` leaves that key as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UvEdit {
    /// The new `uvs`.
    pub uvs: Option<UvsMode>,
    /// The new `uv1`.
    pub uv1: Option<Uv1Mode>,
    /// The new `uv_resolution`.
    pub uv_resolution: Option<UvResolution>,
}

impl UvEdit {
    /// Sets the edit's keys in sidecar `settings` (an object, or null for none), keeping every
    /// other key.
    pub fn apply(&self, settings: &mut serde_json::Value) -> Result<(), String> {
        if settings.is_null() {
            *settings = serde_json::Value::Object(serde_json::Map::new());
        }
        let serde_json::Value::Object(map) = settings else {
            return Err(format!("import settings must be an object, not {settings}"));
        };
        if let Some(mode) = self.uvs {
            map.insert("uvs".to_owned(), mode.name().into());
        }
        if let Some(mode) = self.uv1 {
            map.insert("uv1".to_owned(), mode.name().into());
        }
        if let Some(resolution) = self.uv_resolution {
            map.insert("uv_resolution".to_owned(), resolution.get().into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_mode_name_reads_back_as_that_mode() {
        for (name, mode) in UvsMode::NAMES {
            assert_eq!(mode.name(), name);
            assert_eq!(
                serde_json::from_value::<UvsMode>(json!(name)).unwrap(),
                mode
            );
            assert_eq!(json!(mode), json!(name), "serialised by name");
        }
        for (name, mode) in Uv1Mode::NAMES {
            assert_eq!(mode.name(), name);
            assert_eq!(
                serde_json::from_value::<Uv1Mode>(json!(name)).unwrap(),
                mode
            );
            assert_eq!(json!(mode), json!(name), "serialised by name");
        }
    }

    #[test]
    fn an_edit_sets_only_its_keys() {
        let mut settings = json!({"meshlets": "auto", "uvs": "regenerate"});
        let edit = UvEdit {
            uv1: Some(Uv1Mode::Generate),
            uv_resolution: Some(UvResolution::new(512).unwrap()),
            ..UvEdit::default()
        };
        edit.apply(&mut settings).unwrap();
        assert_eq!(
            settings,
            json!({"meshlets": "auto", "uvs": "regenerate", "uv1": "generate", "uv_resolution": 512})
        );
        let mut none = serde_json::Value::Null;
        edit.apply(&mut none).unwrap();
        assert_eq!(none, json!({"uv1": "generate", "uv_resolution": 512}));
        let err = edit.apply(&mut json!([1])).unwrap_err();
        assert!(err.contains("must be an object"), "{err}");
    }

    #[test]
    fn resolution_bounds_are_inclusive() {
        for ok in [16, 16384] {
            assert_eq!(UvResolution::new(ok).unwrap().get(), ok);
        }
        for bad in [15, 16385] {
            let err = UvResolution::new(bad).unwrap_err();
            assert!(
                err.contains("uv_resolution") && err.contains(&bad.to_string()),
                "{err}"
            );
        }
    }

    #[test]
    fn a_sidecar_resolution_must_be_a_whole_number_in_range() {
        assert_eq!(
            serde_json::from_value::<UvResolution>(json!(16)).unwrap(),
            UvResolution::new(16).unwrap()
        );
        for (value, needle) in [
            (json!(512.5), "whole number"),
            (json!(-1), "whole number"),
            (json!("1024"), "whole number"),
            (json!(5_000_000_000_u64), "whole number"),
            (json!(8), "outside 16..=16384"),
            (json!(16385), "outside 16..=16384"),
        ] {
            let err = serde_json::from_value::<UvResolution>(value.clone())
                .unwrap_err()
                .to_string();
            assert!(err.contains("uv_resolution"), "{value}: {err}");
            assert!(err.contains(needle), "{value}: {err}");
        }
    }
}
