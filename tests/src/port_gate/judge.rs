//! The gate's verdicts: what the engine reported, judged against the manifest. Each returns the
//! problems found (none: the check passed); an empty input is a problem, never a pass.

use std::collections::BTreeMap;

use concordia_interchange::UnitStatus;
use concordia_replay::{AssertEvalResult, AssertStatus, Playtest, Replay, ReplayRunResult};
use concordia_translate::methods::{TranslateListResult, TranslateVerifyResult};

use super::manifest::GateManifest;

/// A file's content hash, by project-relative path.
pub type Snapshot = BTreeMap<String, [u8; 32]>;

/// The import into a copy of the port project left its committed import as it was.
pub fn import(dest: &str, before: &Snapshot, after: &Snapshot, blocked: u32) -> Vec<String> {
    let mut problems = Vec::new();
    if before.is_empty() {
        problems.push(format!(
            "nothing is committed under {dest}: commit the import before the gate checks it"
        ));
    }
    let changed: Vec<&str> = before
        .keys()
        .chain(after.keys())
        .filter(|path| before.get(*path) != after.get(*path))
        .map(String::as_str)
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    if !changed.is_empty() {
        problems.push(format!(
            "the import is not reproducible: {} files under {dest} differ from the committed ones: {}",
            changed.len(),
            changed.join(", ")
        ));
    }
    if blocked > 0 {
        problems.push(format!(
            "the import report has {blocked} blocked entries (import.report lists them)"
        ));
    }
    problems
}

/// Every script of the slice closure has a verified unit, or one excluded from the port.
pub fn units(closure: &[String], list: &TranslateListResult) -> Vec<String> {
    if closure.is_empty() {
        return vec!["the slice closure has no scripts: check the slice manifest's entries".into()];
    }
    closure
        .iter()
        .filter_map(|id| match list.units.iter().find(|u| &u.id == id) {
            None => Some(format!("{id}: no translation unit (port/units)")),
            Some(u) if !matches!(u.status, UnitStatus::Verified | UnitStatus::Excluded) => {
                Some(format!("{id}: {:?}, not Verified", u.status))
            }
            Some(_) => None,
        })
        .collect()
}

/// A unit's oracle suites are green with at least the Godot baseline's assertions.
pub fn parity(unit: &str, verify: &TranslateVerifyResult) -> Vec<String> {
    if verify.suites.is_empty() {
        return vec![format!("{unit}: no oracle suites are linked")];
    }
    let mut problems: Vec<String> = verify
        .suites
        .iter()
        .filter_map(|s| {
            s.problem
                .as_ref()
                .map(|p| format!("{unit}: {}: {p}", s.suite))
        })
        .collect();
    if problems.is_empty() && !verify.ok {
        problems.push(format!("{unit}: translate.verify is not ok"));
    }
    problems
}

/// The playtest and replay agree with the manifest: one scene, the playtest over the replay.
pub fn playthrough_files(
    manifest: &GateManifest,
    playtest: &Playtest,
    replay: &Replay,
) -> Vec<String> {
    let mut problems = Vec::new();
    let p = &manifest.playthrough;
    if playtest.assertions.is_empty() {
        problems.push(format!("{}: no assertions", p.playtest));
    }
    if playtest.replay.as_deref() != Some(p.replay.as_str()) {
        problems.push(format!(
            "{}: replay is {:?}; it must be {:?}, so its assertions run over the recorded inputs",
            p.playtest, playtest.replay, p.replay
        ));
    }
    for (file, scene) in [
        (&p.playtest, &playtest.scene),
        (&p.replay, &replay.header.scene),
    ] {
        if scene != &manifest.scene {
            problems.push(format!(
                "{file}: scene {scene:?} is not {:?}",
                manifest.scene
            ));
        }
    }
    if let Some(shot) = manifest
        .goldens
        .shots
        .iter()
        .find(|s| s.tick > replay.ticks)
    {
        problems.push(format!(
            "golden {} is at tick {}, past the replay's {} ticks",
            shot.name, shot.tick, replay.ticks
        ));
    }
    problems
}

/// Every assertion of the playthrough passed.
pub fn assertions(threads: u32, eval: &AssertEvalResult) -> Vec<String> {
    if eval.results.is_empty() {
        return vec![format!(
            "{threads} threads: assert.eval checked no assertions"
        )];
    }
    eval.results
        .iter()
        .filter(|r| r.status != AssertStatus::passed)
        .map(|r| {
            format!(
                "{threads} threads: {:?} {:?} (decided at {:?})",
                r.assertion, r.status, r.decided_at
            )
        })
        .collect()
}

/// Each run matched its recording, and every thread count reached the same world.
pub fn replays(runs: &[(u32, ReplayRunResult)]) -> Vec<String> {
    if runs.len() < 2 {
        return vec!["the replay must run at two thread counts or more".into()];
    }
    let mut problems: Vec<String> = runs.iter().filter_map(|(t, r)| replay_run(*t, r)).collect();
    problems.extend(
        runs.iter()
            .filter(|(_, r)| r.matched == 0)
            .map(|(t, _)| format!("{t} threads: the replay matched no checkpoints")),
    );
    let (first_threads, first) = &runs[0];
    for (threads, run) in &runs[1..] {
        if run.world_hash != first.world_hash || run.checkpoints != first.checkpoints {
            problems.push(format!(
                "{threads} threads end in world {} but {first_threads} in {}",
                run.world_hash, first.world_hash
            ));
        }
    }
    problems
}

/// One run's problem, if it diverged or was refused.
pub fn replay_run(threads: u32, run: &ReplayRunResult) -> Option<String> {
    if run.ok {
        return None;
    }
    let why = match (&run.divergence, run.mismatches.first()) {
        (Some(d), _) => format!(
            "diverged at tick {} (last match {:?}; parts {})",
            d.tick,
            d.last_matching_tick,
            d.parts.join(", ")
        ),
        (None, Some(m)) => format!(
            "was refused: {} was {} but is {}",
            m.field, m.recorded, m.current
        ),
        (None, None) => "is not ok".into(),
    };
    Some(format!("{threads} threads: the replay {why}"))
}

#[cfg(test)]
mod tests {
    use concordia_replay::{AssertOutcome, Divergence, TickHash};
    use concordia_translate::methods::{SuiteParity, UnitSummary};

    use super::*;

    fn snap(files: &[(&str, u8)]) -> Snapshot {
        files
            .iter()
            .map(|(p, b)| ((*p).to_owned(), [*b; 32]))
            .collect()
    }

    #[test]
    fn a_reproduced_import_passes_and_any_change_is_named() {
        let committed = snap(&[("imported/a.scene.ron", 1), ("imported/b.ron", 2)]);
        assert!(import("imported", &committed, &committed, 0).is_empty());
        let changed = snap(&[("imported/a.scene.ron", 9), ("imported/c.ron", 3)]);
        let problems = import("imported", &committed, &changed, 2);
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].contains("3 files"), "{problems:?}");
        assert!(problems[0].contains("imported/a.scene.ron, imported/b.ron, imported/c.ron"));
        assert!(problems[1].contains("2 blocked"), "{problems:?}");
    }

    #[test]
    fn an_empty_committed_import_fails() {
        let problems = import("imported", &Snapshot::new(), &Snapshot::new(), 0);
        assert!(problems[0].contains("nothing is committed"), "{problems:?}");
    }

    fn unit(id: &str, status: UnitStatus) -> UnitSummary {
        UnitSummary {
            id: id.into(),
            status,
            singleton: None,
            oracle_suites: vec!["Suite".into()],
            playtests: vec![],
            note: None,
            reason: (status == UnitStatus::Excluded).then(|| "not ported".into()),
            dependencies: vec![],
            ready: None,
        }
    }

    #[test]
    fn every_closure_script_needs_a_verified_unit() {
        let list = TranslateListResult {
            units: vec![
                unit("a.gd", UnitStatus::Verified),
                unit("b.gd", UnitStatus::Translated),
                unit("outside.gd", UnitStatus::Untranslated),
                unit("d.gd", UnitStatus::Excluded),
            ],
        };
        let closure = ["a.gd", "b.gd", "c.gd", "d.gd"].map(String::from);
        let problems = units(&closure, &list);
        assert_eq!(
            problems,
            [
                "b.gd: Translated, not Verified",
                "c.gd: no translation unit (port/units)"
            ]
        );
        assert!(units(&closure[..1], &list).is_empty());
        assert!(units(&[], &list)[0].contains("no scripts"));
    }

    fn verify(problem: Option<&str>) -> TranslateVerifyResult {
        TranslateVerifyResult {
            ok: problem.is_none(),
            suites: vec![SuiteParity {
                suite: "Combat".into(),
                baseline: Some(40),
                assertions: 38,
                passed: true,
                problem: problem.map(String::from),
            }],
            assertions: vec![],
            passed: 0,
            failed: 0,
        }
    }

    #[test]
    fn parity_reports_each_suites_problem() {
        assert!(parity("a.gd", &verify(None)).is_empty());
        let problems = parity(
            "a.gd",
            &verify(Some("38 assertions, under the baseline's 40")),
        );
        assert_eq!(
            problems,
            ["a.gd: Combat: 38 assertions, under the baseline's 40"]
        );
        let mut none = verify(None);
        none.suites.clear();
        assert_eq!(parity("a.gd", &none), ["a.gd: no oracle suites are linked"]);
    }

    fn outcome(status: AssertStatus) -> AssertOutcome {
        AssertOutcome {
            assertion: "eventually: true".into(),
            status,
            decided_at: Some(5),
            witness: BTreeMap::new(),
        }
    }

    #[test]
    fn every_assertion_must_pass() {
        let eval = |results| AssertEvalResult {
            ok: false,
            results,
            ticks: 10,
        };
        assert!(assertions(1, &eval(vec![outcome(AssertStatus::passed)])).is_empty());
        let problems = assertions(8, &eval(vec![outcome(AssertStatus::undecided)]));
        assert!(problems[0].starts_with("8 threads"), "{problems:?}");
        assert!(problems[0].contains("undecided"), "{problems:?}");
        assert!(assertions(1, &eval(vec![]))[0].contains("no assertions"));
    }

    fn run(world: &str) -> ReplayRunResult {
        ReplayRunResult {
            ok: true,
            ticks: 120,
            matched: 3,
            divergence: None,
            mismatches: vec![],
            checkpoints: vec![TickHash {
                tick: 60,
                world_hash: world.into(),
            }],
            world_hash: world.into(),
            elapsed_ms: 1.0,
        }
    }

    #[test]
    fn replays_must_match_and_agree_across_threads() {
        assert!(replays(&[(1, run("aa")), (8, run("aa"))]).is_empty());
        let problems = replays(&[(1, run("aa")), (8, run("bb"))]);
        assert_eq!(problems, ["8 threads end in world bb but 1 in aa"]);
        assert!(replays(&[(1, run("aa"))])[0].contains("two thread counts"));
        let mut diverged = run("aa");
        diverged.ok = false;
        diverged.divergence = Some(Divergence {
            tick: 61,
            last_matching_tick: Some(60),
            parts_tick: 61,
            parts: vec!["Transform".into()],
            expected: "aa".into(),
            actual: "cc".into(),
            fields: vec![],
            fields_note: None,
            suspect_system: None,
        });
        let problems = replays(&[(1, run("aa")), (8, diverged)]);
        assert!(
            problems[0].contains("8 threads: the replay diverged at tick 61"),
            "{problems:?}"
        );
    }

    #[test]
    fn a_replay_that_matched_nothing_fails() {
        let mut empty = run("aa");
        empty.matched = 0;
        assert_eq!(
            replay_run(1, &empty),
            None,
            "a prefix may end before a checkpoint"
        );
        let problems = replays(&[(1, run("aa")), (8, empty)]);
        assert_eq!(problems, ["8 threads: the replay matched no checkpoints"]);
    }

    fn replay(scene: &str, ticks: u64) -> Replay {
        let header = concordia_replay::ReplayHeader {
            engine: "0.0.0".into(),
            platform: None,
            manifest_hash: None,
            scene: scene.into(),
            scene_hash: "0".repeat(64),
            seed: 1,
            rate_hz: 60,
            threads: 1,
            checkpoint_every: 60,
            modules: vec![],
            recorded_by: "agent:qa".into(),
            task: None,
        };
        Replay {
            version: concordia_replay::FORMAT_VERSION,
            header,
            ticks,
            inputs: vec![],
            external: vec![],
            checkpoints: vec![],
            hashes: vec![],
        }
    }

    fn manifest() -> GateManifest {
        GateManifest {
            version: 1,
            scene: "scenes/level.scene.ron".into(),
            slice: "port/slice.ron".into(),
            import: crate::port_gate::manifest::ImportExpect {
                format: "godot".into(),
                dest: "imported".into(),
            },
            oracle: crate::port_gate::manifest::OracleExpect { runs: vec![] },
            playthrough: crate::port_gate::manifest::PlaythroughExpect {
                playtest: "tests/playtests/level.playtest.ron".into(),
                replay: "tests/replays/level.replay.ron".into(),
                threads: vec![1, 8],
            },
            goldens: crate::port_gate::manifest::GoldensExpect {
                suite: "level".into(),
                shots: vec![crate::port_gate::manifest::Shot {
                    name: "combat".into(),
                    tick: 900,
                    camera: None,
                    width: 64,
                    height: 64,
                }],
            },
        }
    }

    fn playtest(scene: &str, replay: Option<&str>, assertions: &[&str]) -> Playtest {
        Playtest {
            scene: scene.into(),
            max_ticks: 1200,
            inputs: vec![],
            replay: replay.map(String::from),
            assertions: assertions.iter().map(|a| (*a).to_owned()).collect(),
        }
    }

    #[test]
    fn the_playthrough_files_must_agree_with_the_manifest() {
        let m = manifest();
        let good = playtest(&m.scene, Some(&m.playthrough.replay), &["eventually: true"]);
        assert!(playthrough_files(&m, &good, &replay(&m.scene, 1200)).is_empty());
        let bad = playtest("scenes/other.scene.ron", None, &[]);
        let problems = playthrough_files(&m, &bad, &replay("scenes/x.scene.ron", 600));
        assert_eq!(problems.len(), 5, "{problems:?}");
        for needle in [
            "no assertions",
            "replay is None",
            "other.scene",
            "x.scene",
            "past the",
        ] {
            assert!(
                problems.iter().any(|p| p.contains(needle)),
                "{needle}: {problems:?}"
            );
        }
    }
}
