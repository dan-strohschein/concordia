//! The cues and sounds a play session can use, loaded from the asset database: every imported
//! cue and every imported sound (played as a one-sound cue, Unreal's `USoundBase` taking a wave or
//! a cue; M21 21.38) at play start, and any other on demand (previews, `audio.render`).

use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_assets::{AssetDb, AssetKind, AssetRef};

use crate::bus::MASTER;
use crate::cue::{Cue, CueSound};
use crate::sound::{LoadedSound, Sound};
use crate::spatial::Spatial;

/// Loaded cues and their sounds, by reference.
#[derive(Debug, Clone, Default)]
pub struct AudioLibrary {
    cues: BTreeMap<AssetRef, Arc<Cue>>,
    /// Imported sounds as one-sound cues, by the sound's reference.
    sound_cues: BTreeMap<AssetRef, Arc<Cue>>,
    sounds: BTreeMap<AssetRef, LoadedSound>,
}

impl AudioLibrary {
    /// Every imported cue and sound and the sounds they name; problems (a missing sound, a bad
    /// artifact) are described and the cue is left out.
    pub fn load_all(db: &mut AssetDb) -> (Self, Vec<String>) {
        let mut library = Self::default();
        let mut problems = Vec::new();
        let listed: Vec<(bool, AssetRef)> = db
            .list()
            .into_iter()
            .filter(|a| a.importer == "cue" || a.importer == "sound")
            .filter_map(|a| Some((a.importer == "cue", format!("asset:{}", a.id).parse().ok()?)))
            .collect();
        for (is_cue, reference) in listed {
            let loaded = match is_cue {
                true => library.ensure(db, &reference).map(drop),
                false => library.ensure_sound_cue(db, &reference),
            };
            if let Err(problem) = loaded {
                problems.push(problem);
            }
        }
        (library, problems)
    }

    /// Loads `cue` and its sounds unless already loaded.
    pub fn ensure(&mut self, db: &mut AssetDb, cue: &AssetRef) -> Result<Arc<Cue>, String> {
        if let Some(loaded) = self.cues.get(cue) {
            return Ok(loaded.clone());
        }
        let loaded: Cue = db
            .load(cue, AssetKind::Cue)
            .map_err(|e| format!("cue {cue}: {e}"))?;
        for entry in &loaded.sounds {
            self.ensure_sound(db, &entry.sound)
                .map_err(|e| format!("cue {cue}: {e}"))?;
        }
        let loaded = Arc::new(loaded);
        self.cues.insert(cue.clone(), loaded.clone());
        Ok(loaded)
    }

    /// Loads `sound` and makes it playable as a cue of its own: one sound on Master, positioned
    /// when its entity has a `Transform`, not looping.
    fn ensure_sound_cue(&mut self, db: &mut AssetDb, sound: &AssetRef) -> Result<(), String> {
        self.ensure_sound(db, sound)?;
        let cue = Cue {
            sounds: vec![CueSound {
                sound: sound.clone(),
                weight: 1,
            }],
            bus: MASTER.to_owned(),
            spatial: Some(Spatial::default()),
            ..Cue::default()
        };
        self.sound_cues
            .entry(sound.clone())
            .or_insert_with(|| Arc::new(cue));
        Ok(())
    }

    /// Loads `sound` unless already loaded.
    fn ensure_sound(&mut self, db: &mut AssetDb, sound: &AssetRef) -> Result<(), String> {
        if self.sounds.contains_key(sound) {
            return Ok(());
        }
        let loaded: Sound = db
            .load(sound, AssetKind::Sound)
            .map_err(|e| format!("sound {sound}: {e}"))?;
        self.sounds.insert(sound.clone(), loaded.into());
        Ok(())
    }

    /// A loaded cue (an imported sound is its own cue).
    pub fn cue(&self, cue: &AssetRef) -> Option<&Arc<Cue>> {
        self.cues.get(cue).or_else(|| self.sound_cues.get(cue))
    }

    /// A loaded sound.
    pub fn sound(&self, sound: &AssetRef) -> Option<&LoadedSound> {
        self.sounds.get(sound)
    }

    /// How many cues are loaded (imported sounds' own cues aside).
    pub fn cues(&self) -> usize {
        self.cues.len()
    }
}
