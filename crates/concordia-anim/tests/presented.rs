//! `PresentedPose` (M12 12.6a, R2, ADR-0262): presentation-only, so simulation processors can't
//! read it (ADR-0063's schedule check) and presentation processors may write it.

use std::sync::Arc;

use concordia_anim::{AnimLibrary, Pose, PresentedPose, add_processors, register_presentation};
use concordia_core::time::TickRate;
use concordia_terra::{Phase, Schedule, ScheduleError, SimLoop, World, processor};

/// The animation processors plus `extra`, checked against a world prepared for play.
fn check(extra: impl FnOnce(&mut Schedule)) -> Result<(), ScheduleError> {
    let mut world = World::new();
    register_presentation(&mut world);
    let mut schedule = Schedule::new();
    add_processors(&mut schedule, Arc::new(AnimLibrary::new()));
    extra(&mut schedule);
    SimLoop::new(TickRate::HZ_60, schedule, &mut world).map(|_| ())
}

#[test]
fn simulation_processor_reading_presented_pose_is_a_schedule_error() {
    for phase in [Phase::PostPhysics, Phase::FrameEnd] {
        let err = check(|s| {
            s.add_processor(
                processor("game.peek", phase)
                    .reads::<PresentedPose>()
                    .run(|_, _| {}),
            );
        })
        .expect_err("a simulation processor reading PresentedPose is refused");
        assert!(
            matches!(
                &err,
                ScheduleError::SimulationReadsPresentation { processor, component }
                    if processor == "game.peek" && component == "PresentedPose"
            ),
            "{phase:?}: {err:?}"
        );
    }
    // A presentation processor (`rig.present`'s shape) reads `Pose` and writes it.
    check(|s| {
        s.add_processor(
            processor("test.present", Phase::Presentation)
                .reads::<Pose>()
                .writes_presentation::<PresentedPose>()
                .run(|_, _| {}),
        );
    })
    .expect("presentation processors write PresentedPose");
}

#[test]
fn presented_pose_is_presentation_only_by_its_type() {
    let mut world = World::new();
    register_presentation(&mut world);
    assert!(world.is_presentation("PresentedPose"));
    let mut other = World::new();
    let mut ids = concordia_core::id::DeterministicIdGen::new(1);
    let id = other.spawn(&mut ids).unwrap();
    other
        .insert(id, PresentedPose::from(Pose::default()))
        .unwrap();
    assert!(
        other.is_presentation("PresentedPose"),
        "#[reflect(presentation)] marks it on first insert"
    );
}
