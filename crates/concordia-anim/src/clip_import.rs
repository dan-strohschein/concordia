//! `.clip.ron` → a skeleton clip (`clip/<file stem>`, `ClipData`) that `AnimPlayer` plays (M12
//! 12.10a, R7). Bone-track clips convert directly; a clip naming a rig is baked by an injected
//! [`ClipBaker`], which the rig module supplies, so animation never depends on rigging.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;
use std::sync::Arc;

use concordia_assets::{
    Artifact, AssetError, AssetKind, AssetRef, ClipData, ImportInput, ImportOutput, Importer,
    encode,
};
use concordia_core::id::EntityId;

use crate::clip::validate_clip;
use crate::clip_text::{Clip, ClipDiagnostic, ClipDiagnosticKind, describe, read_clip};

/// The clip importer's own output version (the baker's version is added to it); 2 (M21 21.20):
/// property tracks; 3 (M21 21.88): keyed bones and exact lengths.
const VERSION: u32 = 3;

/// Bakes a clip that names a rig into a skeleton clip by evaluating the rig at every frame.
pub trait ClipBaker: Send + Sync {
    /// Bumped when baked output changes (part of the clip importer's version).
    fn version(&self) -> u32;

    /// Assets the bake reads beyond the clip's rig (its skeleton, say); their artifacts arrive
    /// in `dependencies`, and editing one re-imports the clip.
    fn dependencies(&self, _clip: &Clip) -> Vec<AssetRef> {
        Vec::new()
    }

    /// The skeleton clip named `name` for `clip`; `dependencies` holds the rig's artifact and
    /// those [`Self::dependencies`] named, when imported.
    fn bake(
        &self,
        name: &str,
        clip: &Clip,
        dependencies: &BTreeMap<AssetRef, Artifact>,
    ) -> Result<ClipData, Vec<ClipDiagnostic>>;
}

/// The clip importer: `*.clip.ron`, no settings, one `clip/<stem>` artifact.
#[derive(Clone, Default)]
pub struct ClipImporter {
    baker: Option<Arc<dyn ClipBaker>>,
}

impl ClipImporter {
    /// An importer that bakes rig clips through `baker`.
    pub fn with_baker(baker: Arc<dyn ClipBaker>) -> Self {
        Self { baker: Some(baker) }
    }

    /// `clip` as a skeleton clip named `name`, baked when it names a rig.
    fn skeleton_clip(
        &self,
        name: &str,
        clip: &Clip,
        input: &ImportInput<'_>,
    ) -> Result<ClipData, Vec<ClipDiagnostic>> {
        if clip.rig.is_none() {
            let target = EntityId::try_from(input.sub_ids.parent().as_uuid())
                .map_err(|e| vec![bake_error("", e.to_string())])?;
            return clip.bone_clip(name, target);
        }
        match &self.baker {
            Some(baker) => baker.bake(name, clip, input.dependencies),
            None => Err(vec![no_baker(clip)]),
        }
    }
}

impl fmt::Debug for ClipImporter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClipImporter")
            .field("baker", &self.baker.is_some())
            .finish()
    }
}

impl Importer for ClipImporter {
    fn name(&self) -> &'static str {
        "clip"
    }

    /// The artifact is named from the file's stem and a bone clip targets the file's asset.
    fn keys_on_identity(&self) -> bool {
        true
    }

    fn version(&self) -> u32 {
        let baker = self.baker.as_ref().map_or(0, |b| b.version());
        VERSION.wrapping_add(baker.wrapping_mul(1 << 8))
    }
    fn output_types(&self) -> Vec<&'static concordia_reflect::TypeInfo> {
        vec![<concordia_assets::ClipData as concordia_reflect::Reflect>::type_info()]
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["clip.ron"]
    }

    fn default_settings(&self) -> serde_json::Value {
        serde_json::Value::Object(Default::default())
    }

    fn dependencies(&self, _path: &Path, bytes: &[u8]) -> Vec<AssetRef> {
        let Some(clip) = std::str::from_utf8(bytes)
            .ok()
            .and_then(|t| read_clip(t).ok())
        else {
            return Vec::new();
        };
        let extra = self
            .baker
            .as_ref()
            .map(|b| b.dependencies(&clip))
            .unwrap_or_default();
        let all: BTreeSet<AssetRef> = clip.rig.iter().cloned().chain(extra).collect();
        all.into_iter().collect()
    }

    fn import(&self, input: ImportInput<'_>) -> Result<ImportOutput, AssetError> {
        let fail = |reason: String| AssetError::Import {
            path: input.path.to_path_buf(),
            reason,
        };
        let text = std::str::from_utf8(input.bytes).map_err(|e| fail(e.to_string()))?;
        let clip = read_clip(text).map_err(|p| fail(describe(&p)))?;
        let name = stem(input.path);
        let data = self
            .skeleton_clip(&name, &clip, &input)
            .map_err(|p| fail(describe(&p)))?;
        validate_clip(&data).map_err(|e| fail(format!("the baked clip is invalid: {e}")))?;
        let sub = format!("clip/{name}");
        input.sub_ids.id(&sub);
        let mut output = ImportOutput::default();
        output.artifacts.insert(
            sub,
            Artifact {
                kind: AssetKind::Clip,
                bytes: encode(&data)?,
            },
        );
        Ok(output)
    }
}

/// The importers `[anim]` registers: `.clip.ron`, with no baker (the rig module adds one).
pub fn importers() -> Vec<Arc<dyn Importer>> {
    vec![Arc::new(ClipImporter::default())]
}

/// The file name without `.clip.ron`.
fn stem(path: &Path) -> String {
    let file = path.file_name().and_then(|f| f.to_str()).unwrap_or("clip");
    let lower = file.to_ascii_lowercase();
    match lower.strip_suffix(".clip.ron") {
        Some(rest) => file[..rest.len()].to_owned(),
        None => file.to_owned(),
    }
}

fn no_baker(clip: &Clip) -> ClipDiagnostic {
    let rig = clip
        .rig
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_default();
    bake_error(
        "/rig",
        format!("the clip keys rig {rig}, and no clip baker is registered to bake it"),
    )
    .suggesting(Some(
        "add [rig] to concordia.toml (the rig module bakes control clips), or bake the clip to bones".to_owned(),
    ))
}

fn bake_error(path: &str, message: String) -> ClipDiagnostic {
    ClipDiagnostic::new(ClipDiagnosticKind::Bake, path, message)
}
