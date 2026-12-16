//! `PoseSources` (M12 12.6a, R3): several pose sources asked in order, the first answer winning,
//! with a generation that moves whenever any source's does.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use concordia_anim::{Pose, PoseSource, PoseSources, Skeleton, SourcedPose};
use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_terra::World;

/// A source that poses every entity with `bones` copies of the default transform, at a
/// generation the test sets.
#[derive(Debug)]
struct Fixed {
    bones: Option<usize>,
    generation: AtomicU64,
}

impl Fixed {
    fn new(bones: Option<usize>, generation: u64) -> Arc<Self> {
        Arc::new(Self {
            bones,
            generation: AtomicU64::new(generation),
        })
    }
}

impl PoseSource for Fixed {
    fn pose(&self, _: &World, _: EntityId) -> Option<SourcedPose> {
        let bones = self.bones?;
        Some(SourcedPose {
            skeleton: Arc::new(Skeleton::new(Vec::new()).unwrap()),
            pose: Pose {
                bones: vec![Default::default(); bones],
                properties: Vec::new(),
            },
        })
    }

    fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }
}

fn entity() -> (World, EntityId) {
    let mut world = World::new();
    let id = world.spawn(&mut DeterministicIdGen::new(1)).unwrap();
    (world, id)
}

#[test]
fn pose_sources_ask_in_order_and_the_first_answer_wins() {
    let (world, id) = entity();
    let none = PoseSources::default();
    assert!(none.is_empty());
    assert_eq!(none.pose(&world, id), None);
    let sources = PoseSources::default()
        .with(Fixed::new(None, 0))
        .with(Fixed::new(Some(2), 0))
        .with(Fixed::new(Some(3), 0));
    assert!(!sources.is_empty());
    let pose = sources.pose(&world, id).expect("the second source answers");
    assert_eq!(
        pose.pose.bones.len(),
        2,
        "the first answer wins, not the last"
    );
}

#[test]
fn pose_sources_generation_moves_with_any_source() {
    let (a, b) = (Fixed::new(None, 3), Fixed::new(None, 5));
    let sources = PoseSources::default().with(a.clone()).with(b.clone());
    assert_eq!(
        sources.generation(),
        8,
        "the sum of the sources' generations"
    );
    b.generation.fetch_add(1, Ordering::SeqCst);
    assert_eq!(sources.generation(), 9);
    a.generation.fetch_add(1, Ordering::SeqCst);
    assert_eq!(sources.generation(), 10);
}
