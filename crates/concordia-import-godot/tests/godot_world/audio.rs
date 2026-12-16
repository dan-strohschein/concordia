//! Audio (D5): the bus layout becomes a `.buses.ron`, and stream players become emitters
//! playing generated `.cue.ron` cues.

use concordia_audio::{AudioEmitter, BusGraph, read_buses, read_cue};
use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;

use crate::engine::*;
use crate::support::*;

const BUSES: &str = r#"[gd_resource type="AudioBusLayout" format=3]

[sub_resource type="AudioEffectReverb" id="AudioEffectReverb_sfx"]
resource_name = "Reverb"
room_size = 0.4

[resource]
bus/0/volume_db = -1.5
bus/1/name = &"SFX"
bus/1/solo = false
bus/1/mute = false
bus/1/bypass_fx = false
bus/1/volume_db = -3.0
bus/1/send = &"Master"
bus/1/effect/0/effect = SubResource("AudioEffectReverb_sfx")
bus/1/effect/0/enabled = true
bus/2/name = &"Music"
bus/2/mute = true
bus/2/volume_db = -6.0
bus/2/send = &"Master"
bus/3/name = &"Voice"
bus/3/send = &"Music"
"#;

/// A 16-bit mono PCM WAV of `samples` zeros at 48 kHz.
fn wav(samples: u32) -> Vec<u8> {
    let data = samples * 2;
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&48_000u32.to_le_bytes());
    out.extend_from_slice(&96_000u32.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    out.resize(out.len() + data as usize, 0);
    out
}

const PLAYERS: &str = r#"[gd_scene format=3]

[ext_resource type="AudioStream" path="res://sounds/theme.wav" id="1_theme"]
[ext_resource type="AudioStream" path="res://sounds/chime.wav" id="2_chime"]

[node name="Room" type="Node3D"]

[node name="Music" type="AudioStreamPlayer" parent="."]
stream = ExtResource("1_theme")
volume_db = -6.0
pitch_scale = 2.0
autoplay = true
bus = &"Music"

[node name="Chime" type="AudioStreamPlayer3D" parent="."]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 2, 1, 0)
stream = ExtResource("2_chime")
unit_size = 4.0
max_distance = 30.0
max_polyphony = 3
bus = &"SFX"
doppler_tracking = 2

[node name="Silent" type="AudioStreamPlayer" parent="."]
"#;

#[test]
fn bus_layout_tres_maps_to_audio_bus_config() {
    let p = Project::new();
    p.write("default_bus_layout.tres", BUSES);
    let doc = p.read();
    let names: Vec<&str> = doc.audio_buses.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["Master", "SFX", "Music", "Voice"]);
    let bus = |n: &str| doc.audio_buses.iter().find(|b| b.name == n).unwrap();
    assert_eq!(bus("Master").volume_db, -1.5);
    assert_eq!(bus("Master").send, None);
    assert_eq!(bus("SFX").volume_db, -3.0);
    assert_eq!(bus("SFX").send.as_deref(), Some("Master"));
    assert!(bus("Music").mute);
    assert_eq!(bus("Voice").send.as_deref(), Some("Music"));
    assert_eq!(bus("Voice").volume_db, 0.0, "Godot's default");
    assert!(
        doc.report.entries.iter().any(|e| e.source_ref.file
            == "godot:res://default_bus_layout.tres"
            && e.feature == "bus/1/effect/0/effect"
            && e.severity == Severity::Dropped),
        "bus effects are reported: {:#?}",
        doc.report.entries
    );

    let plan = p.lower(&doc);
    let path = format!("{DEST}/audio/default_bus_layout.buses.ron");
    let layout = read_buses(text(&plan, &path)).expect("the engine reads the layout");
    let graph = BusGraph::new(&layout).unwrap();
    let sfx = graph.index("SFX").unwrap();
    assert_eq!(graph.gain_db(sfx), -3.0);
    assert_eq!(graph.parent(sfx).map(|b| b.get()), Some(0));
    assert!(graph.muted(graph.index("Music").unwrap()));
    assert_eq!(
        graph.parent(graph.index("Voice").unwrap()),
        graph.index("Music")
    );
    assert_eq!(graph.gain_db(concordia_audio::BusIndex::MASTER), -1.5);
    assert!(
        plan.report
            .entries
            .iter()
            .any(|e| e.feature == "audio_buses" && e.message.contains(&path)),
        "the report says where the layout is and how to use it"
    );
}

const EFFECT_BUSES: &str = r#"[gd_resource type="AudioBusLayout" format=3]

[sub_resource type="AudioEffectLowPassFilter" id="Low"]
cutoff_hz = 800.0
resonance = 1.0

[sub_resource type="AudioEffectHighPassFilter" id="High"]

[sub_resource type="AudioEffectPitchShift" id="Pitch"]
pitch_scale = 0.5
fft_size = 3

[sub_resource type="AudioEffectReverb" id="Room"]

[resource]
bus/1/name = &"SFX"
bus/1/send = &"Master"
bus/1/effect/0/effect = SubResource("Low")
bus/1/effect/0/enabled = true
bus/1/effect/1/effect = SubResource("Room")
bus/1/effect/1/enabled = true
bus/1/effect/2/effect = SubResource("Pitch")
bus/1/effect/2/enabled = false
bus/2/name = &"Music"
bus/2/effect/0/effect = SubResource("High")
"#;

/// M21 21.48 (ADR-0483): low-pass, high-pass and pitch-shift bus effects are kept in order
/// (resonance r as Q = r·√2, a disabled effect bypassed), other effects are dropped and
/// reported, and the lowered `.buses.ron` carries the chains.
#[test]
fn bus_layout_effects_become_bus_effect_chains() {
    let p = Project::new();
    p.write("default_bus_layout.tres", EFFECT_BUSES);
    let doc = p.read();
    let bus = |n: &str| doc.audio_buses.iter().find(|b| b.name == n).unwrap();
    let sfx = &bus("SFX").effects;
    assert_eq!(sfx.len(), 2, "{sfx:?}");
    let IxBusEffect::LowPass { cutoff_hz, q } = sfx[0].effect else {
        panic!("{sfx:?}")
    };
    assert_eq!(cutoff_hz, 800.0);
    assert!((q - std::f64::consts::SQRT_2).abs() < 1e-12);
    assert!(!sfx[0].bypass);
    assert_eq!(sfx[1].effect, IxBusEffect::PitchShift { pitch_scale: 0.5 });
    assert!(sfx[1].bypass, "enabled = false");
    let IxBusEffect::HighPass { cutoff_hz, q } = bus("Music").effects[0].effect else {
        panic!("{:?}", bus("Music"))
    };
    assert_eq!(cutoff_hz, 2000.0, "Godot's default cutoff");
    assert!(
        (q - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12,
        "0.5 is flat"
    );
    let entry = |feature: &str| {
        doc.report
            .entries
            .iter()
            .find(|e| e.feature == feature)
            .unwrap_or_else(|| panic!("{feature}: {:#?}", doc.report.entries))
    };
    assert_eq!(entry("bus/1/effect/1/effect").severity, Severity::Dropped);
    assert_eq!(
        entry("bus/1/effect/0/effect").severity,
        Severity::Approximated
    );
    assert_eq!(
        entry("bus/1/effect/2/effect").severity,
        Severity::Approximated
    );

    let plan = p.lower(&doc);
    let path = format!("{DEST}/audio/default_bus_layout.buses.ron");
    let layout = read_buses(text(&plan, &path)).expect("the engine reads the layout");
    let graph = BusGraph::new(&layout).unwrap();
    let chain = graph.effects(graph.index("SFX").unwrap());
    assert_eq!(chain.len(), 2);
    assert_eq!(
        chain[1].effect,
        concordia_audio::BusEffect::PitchShift { pitch_scale: 0.5 }
    );
    assert!(chain[1].bypass);
    assert_eq!(graph.effects(graph.index("Music").unwrap()).len(), 1);
}

#[test]
fn audio_players_become_emitters_with_cues() {
    let p = Project::new();
    p.bytes("sounds/theme.wav", &wav(480));
    p.bytes("sounds/chime.wav", &wav(240));
    p.write("scenes/room.tscn", PLAYERS);
    let doc = p.read();
    let room = scene(&doc, "scenes/room.tscn");
    let IxComponent::AudioSource {
        clip,
        volume,
        spatial,
        autoplay,
        bus,
        pitch,
        ..
    } = component(node(room, "Music"), "AudioSource")
    else {
        unreachable!()
    };
    assert_eq!(
        clip.as_ref().map(IxId::as_str),
        Some("godot:res://sounds/theme.wav")
    );
    assert!((f64::from(*volume) - 10f64.powf(-6.0 / 20.0)).abs() < 1e-6);
    assert!(!spatial && *autoplay);
    assert_eq!(bus.as_deref(), Some("Music"));
    assert_eq!(*pitch, 2.0);
    let IxComponent::AudioSource {
        spatial,
        min_distance,
        max_distance,
        max_instances,
        autoplay,
        ..
    } = component(node(room, "Chime"), "AudioSource")
    else {
        unreachable!()
    };
    assert!(*spatial && !autoplay);
    assert_eq!((*min_distance, *max_distance), (Some(4.0), Some(30.0)));
    assert_eq!(*max_instances, Some(3));
    assert!(
        doc.assets.iter().any(
            |a| a.id.as_str() == "godot:res://sounds/chime.wav" && a.kind == IxAssetKind::Audio
        )
    );
    assert_reported(&doc.report.entries, "Silent", "stream", Severity::Dropped);

    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let s = read_scene(&plan, "room");
    let music: AudioEmitter = get(entity(&s, "Music"), "AudioEmitter");
    assert!(music.playing, "autoplay starts it with the scene");
    assert!((music.volume_db + 6.0).abs() < 1e-4, "{}", music.volume_db);
    let cue = read_cue(text(&plan, &path_of(&plan, &music.cue))).expect("the engine reads the cue");
    assert_eq!(cue.bus, "Music");
    assert!((cue.pitch_semitones.min - 12.0).abs() < 1e-4);
    assert_eq!(cue.pitch_semitones.min, cue.pitch_semitones.max);
    assert!(cue.spatial.is_none());
    assert_eq!(cue.sounds.len(), 1);
    assert_eq!(
        path_of(&plan, &cue.sounds[0].sound),
        format!("{DEST}/assets/sounds/theme.wav")
    );
    let chime: AudioEmitter = get(entity(&s, "Chime"), "AudioEmitter");
    assert!(!chime.playing, "a player without autoplay waits for play()");
    let cue = read_cue(text(&plan, &path_of(&plan, &chime.cue))).unwrap();
    let spatial = cue.spatial.expect("3D players are positioned");
    assert_eq!((spatial.min_distance, spatial.max_distance), (4.0, 30.0));
    assert_eq!(cue.max_instances, Some(3));
    assert_eq!(cue.bus, "SFX");
    assert!(!has(entity(&s, "Silent"), "AudioEmitter"));
    assert_eq!(
        paths_ending(&plan, ".cue.ron").len(),
        2,
        "one cue per distinct player"
    );
}

const AREA: &str = r#"[gd_scene format=3]

[sub_resource type="BoxShape3D" id="BoxShape3D_zone"]

[node name="Level" type="Node3D"]

[node name="Zone" type="Area3D" parent="."]
monitorable = false

[node name="Shape" type="CollisionShape3D" parent="Zone"]
shape = SubResource("BoxShape3D_zone")
"#;

#[test]
fn every_wav_and_ogg_is_a_sound_and_players_track_playback() {
    let p = Project::new();
    p.bytes("sounds/theme.wav", &wav(480));
    p.bytes("sounds/chime.wav", &wav(240));
    p.bytes("sfx/loose.wav", &wav(120));
    p.bytes("sfx/old.mp3", b"ID3\x04not really an mp3");
    p.write("scenes/room.tscn", PLAYERS);
    let doc = p.read();
    let loose = doc
        .assets
        .iter()
        .find(|a| a.id.as_str() == "godot:res://sfx/loose.wav")
        .expect("a sound no scene names is imported for scripts");
    assert_eq!(loose.kind, IxAssetKind::Audio);
    let theme = doc
        .assets
        .iter()
        .filter(|a| a.id.as_str() == "godot:res://sounds/theme.wav")
        .count();
    assert_eq!(theme, 1, "a player's sound is imported once");
    assert!(!doc.assets.iter().any(|a| a.path.ends_with(".mp3")));
    assert!(
        doc.report.entries.iter().any(|e| e.feature == "mp3"
            && e.severity == Severity::Dropped
            && e.source_ref.file == "godot:res://sfx/old.mp3"),
        "an MP3 is reported: {:#?}",
        doc.report.entries
    );
    let inventory = |ty: &str| {
        doc.inventory
            .iter()
            .find(|i| i.source_type == ty)
            .map(|i| (i.count, i.status))
    };
    assert_eq!(inventory("Audio"), Some((3, IxMapStatus::Mapped)));
    assert_eq!(inventory("MP3 audio"), Some((1, IxMapStatus::Unmapped)));

    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    assert_eq!(
        paths_ending(&plan, "assets/sfx/loose.wav").len(),
        1,
        "the sound is copied for the sound importer"
    );
    let s = read_scene(&plan, "room");
    let playback: concordia_audio::AudioPlayback = get(entity(&s, "Chime"), "AudioPlayback");
    assert_eq!(playback, concordia_audio::AudioPlayback::default());
    assert!(!playback.auto_destroy, "a scene's player stays");
}

#[test]
fn an_area_tracks_overlaps() {
    let p = Project::new();
    p.write("scenes/level.tscn", AREA);
    let doc = p.read();
    let level = scene(&doc, "scenes/level.tscn");
    let IxComponent::OverlapEvents(events) = component(node(level, "Zone"), "OverlapEvents") else {
        unreachable!()
    };
    assert!(events.monitoring, "Godot's default");
    assert!(!events.monitorable);

    let plan = p.lower(&doc);
    let s = read_scene(&plan, "level");
    let events: concordia_physics::OverlapEvents = get(entity(&s, "Zone"), "OverlapEvents");
    assert!(events.monitoring && !events.monitorable);
    assert!(events.overlapping.is_empty());
}
