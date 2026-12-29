//! Position queries (M23a 23a.2, ADR-0301): "where should I stand?" A `.query.ron` makes candidate
//! points, drops the bad ones and scores the rest.

use std::collections::{BTreeMap, BTreeSet};

use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3, portable};
use concordia_nav::{NavAgent, NavMesh, NavMeshes};
use concordia_physics::PhysicsQueries;
use concordia_reflect::Reflect;
use concordia_scene::builtin::Transform;
use serde::{Deserialize, Serialize};

use crate::Curve;
use crate::perception::blocked;
use crate::utility::combine;

/// The most points a query may make.
pub const MAX_POINTS: usize = 1024;

/// The distance to the nearest mate of someone who has none.
const ALONE: f32 = 1e6;

/// How far a point may move to land on the navmesh.
const SNAP: Vec3 = Vec3::new(0.25, 2.0, 0.25);

/// Someone or somewhere a query is about.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Subject")]
pub enum Subject {
    /// The actor that asks.
    #[default]
    Me,
    /// The entity or point in this blackboard key.
    Key(String),
}

/// Makes the candidate points.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Generator")]
pub enum Generator {
    /// Circles around a subject; each starts at world +Z and turns toward +X.
    Ring {
        /// Around whom.
        around: Subject,
        /// Each circle's radius in metres.
        radii: Vec<f32>,
        /// Points on each circle.
        count: u32,
    },
    /// A square of points, row by row from −X −Z.
    Grid {
        /// Around whom.
        around: Subject,
        /// Metres from the middle to an edge.
        half_extent: f32,
        /// Metres between points.
        spacing: f32,
    },
    /// The points of a grid that lie within a radius, on the navmesh the asker stands on.
    NavPoints {
        /// Around whom.
        around: Subject,
        /// Metres.
        radius: f32,
        /// Metres between points.
        spacing: f32,
    },
    /// Like `NavPoints`, keeping only those out of a subject's sight.
    HiddenFrom {
        /// Around whom.
        around: Subject,
        /// Metres.
        radius: f32,
        /// Metres between points.
        spacing: f32,
        /// Out of whose sight.
        from: Subject,
        /// Height of the eyes, and of what must be hidden.
        #[serde(default = "eye_height")]
        eye_height: f32,
    },
}

/// A number about a point.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Measure")]
pub enum Measure {
    /// Metres to a subject.
    Distance(Subject),
    /// Degrees between a subject's facing and the point (0: in front, 180: behind).
    Angle(Subject),
    /// Metres to the nearest other member of the asker's group (a million if there is none).
    NearestMate,
    /// Metres the asker walks to get there (an unreachable point is dropped).
    PathLength,
    /// 1 if a subject could see the point, else 0.
    Sight {
        /// Whose sight.
        from: Subject,
        /// Height of the eyes, and of what is looked at.
        #[serde(default = "eye_height")]
        eye_height: f32,
    },
}

/// Drops points that don't fit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Filter")]
pub enum Filter {
    /// Keeps points whose measure lies within bounds (a missing bound is open).
    Within {
        /// What is measured.
        measure: Measure,
        /// At least.
        #[serde(default)]
        min: Option<f32>,
        /// At most.
        #[serde(default)]
        max: Option<f32>,
    },
    /// Keeps points a subject could see.
    SeenBy {
        /// Whose sight.
        from: Subject,
        /// Height of the eyes, and of what is looked at.
        #[serde(default = "eye_height")]
        eye_height: f32,
    },
    /// Keeps points out of a subject's sight.
    HiddenFrom {
        /// Whose sight.
        from: Subject,
        /// Height of the eyes, and of what is looked at.
        #[serde(default = "eye_height")]
        eye_height: f32,
    },
    /// Keeps points the asker can walk to.
    Reachable,
}

/// One factor of a point's score.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
#[reflect(name = "ai.PointScore")]
pub struct PointScore {
    /// What is measured.
    pub measure: Measure,
    /// The measure that counts as 0 on the curve, and the one that counts as 1.
    pub range: (f32, f32),
    /// The response curve (default: straight).
    #[serde(default = "straight")]
    pub curve: Curve,
}

/// A position query (`.query.ron`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.PositionQuery")]
#[serde(deny_unknown_fields)]
pub struct PositionQuery {
    /// Makes the points.
    pub generator: Generator,
    /// Drops points.
    #[serde(default)]
    pub filters: Vec<Filter>,
    /// Scores the points left (none: the first point wins).
    #[serde(default)]
    pub scores: Vec<PointScore>,
    /// Move points onto the navmesh, dropping those beside it (when the level has one).
    #[serde(default = "yes")]
    pub on_navmesh: bool,
}

fn eye_height() -> f32 {
    1.6
}

fn straight() -> Curve {
    Curve::Linear {
        slope: 1.0,
        intercept: 0.0,
    }
}

fn yes() -> bool {
    true
}

/// Where a subject was when the query started.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Place")]
pub struct Place {
    /// Its position.
    pub position: [f32; 3],
    /// Where it faces (none: a bare point).
    pub facing: Option<[f32; 3]>,
    /// The entity, if it is one.
    pub entity: Option<EntityId>,
}

impl Place {
    /// A bare point.
    pub fn point(position: Vec3) -> Self {
        Self {
            position: position.to_array(),
            facing: None,
            entity: None,
        }
    }

    /// `entity`, believed to be at `position`.
    pub fn entity(entity: EntityId, position: Vec3, rotation: Quat) -> Self {
        Self {
            position: position.to_array(),
            facing: Some((rotation * Vec3::Z).to_array()),
            entity: Some(entity),
        }
    }

    pub(crate) fn of(entity: EntityId, t: &Transform) -> Self {
        Self::entity(entity, t.translation, t.rotation)
    }

    fn at(&self) -> Vec3 {
        Vec3::from_array(self.position)
    }
}

/// The places a query is about, copied when it starts so every point is compared fairly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Places")]
pub struct Places {
    /// The asker.
    pub me: Place,
    /// The others, by blackboard key.
    pub keys: BTreeMap<String, Place>,
    /// Where the other members of the asker's group were.
    #[serde(default)]
    pub mates: Vec<[f32; 3]>,
}

impl Places {
    fn get(&self, subject: &Subject) -> Option<&Place> {
        match subject {
            Subject::Me => Some(&self.me),
            Subject::Key(key) => self.keys.get(key),
        }
    }
}

/// What a query reads of the level.
#[derive(Debug, Clone, Copy)]
pub struct Level<'a> {
    /// The navmesh the asker stands on.
    pub mesh: Option<&'a NavMesh>,
    /// Whether the level has any navmesh.
    pub has_navmesh: bool,
    /// Physics, for lines of sight (none: nothing blocks them).
    pub physics: Option<&'a PhysicsQueries>,
}

impl<'a> Level<'a> {
    /// The level as seen by an asker at `at`: its agent's volume, or the first navmesh under it.
    pub(crate) fn around(
        at: Vec3,
        agent: Option<&NavAgent>,
        meshes: &'a NavMeshes,
        physics: Option<&'a PhysicsQueries>,
    ) -> Self {
        let mesh = match agent.and_then(|a| a.volume) {
            Some(volume) => meshes.get(volume),
            None => meshes
                .iter()
                .map(|(_, m)| m)
                .find(|m| m.nearest_point(at).is_some()),
        };
        Self {
            mesh: mesh.map(|m| m.as_ref()),
            has_navmesh: !meshes.is_empty(),
            physics,
        }
    }

    /// `point` moved onto the navmesh, if one can walk there from `from`. Without any navmesh, the
    /// point itself.
    pub(crate) fn reach(&self, from: Vec3, point: Vec3) -> Option<Vec3> {
        if !self.has_navmesh {
            return Some(point);
        }
        let mesh = self.mesh?;
        let there = mesh.nearest_point_within(point, SNAP)?;
        (mesh.nearest_point(from)?.island == there.island).then_some(there.position)
    }

    /// `point` moved onto the navmesh; none beside it, or without one.
    pub(crate) fn snap(&self, point: Vec3) -> Option<Vec3> {
        let found = self.mesh?.nearest_point_within(point, SNAP)?;
        Some(found.position)
    }
}

/// What became of one point.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.JudgedPoint")]
pub struct JudgedPoint {
    /// Its number, in the order the generator made it.
    pub index: u32,
    /// Where it is.
    pub position: [f32; 3],
    /// Its score (0 when dropped).
    pub score: f32,
    /// Each score's measure, in the query's order (empty when dropped).
    pub measures: Vec<f32>,
    /// Why it was dropped.
    pub dropped: Option<String>,
}

impl PositionQuery {
    /// Checks every number, and that the query makes at most [`MAX_POINTS`].
    pub fn validate(&self) -> Result<(), String> {
        self.generator.validate()?;
        for filter in &self.filters {
            if let Filter::Within { min, max, .. } = filter {
                let bounds = [*min, *max];
                if bounds.iter().flatten().any(|b| !b.is_finite()) {
                    return Err("a filter's bounds must be finite".into());
                }
                if let [Some(min), Some(max)] = bounds
                    && min > max
                {
                    return Err(format!("a filter keeps nothing between {min} and {max}"));
                }
            }
        }
        for score in &self.scores {
            let (a, b) = score.range;
            if !(a.is_finite() && b.is_finite()) || a == b {
                return Err(format!(
                    "a score's range needs two different numbers, not ({a}, {b})"
                ));
            }
        }
        Ok(())
    }

    /// The blackboard keys it reads.
    pub fn keys(&self) -> BTreeSet<&str> {
        let filters = self.filters.iter().filter_map(Filter::subject);
        let scores = self.scores.iter().filter_map(|s| s.measure.subject());
        self.generator
            .subjects()
            .into_iter()
            .chain(filters)
            .chain(scores)
            .filter_map(|s| match s {
                Subject::Key(key) => Some(key.as_str()),
                Subject::Me => None,
            })
            .collect()
    }

    /// Copies the places it is about; an unset key is an error naming it.
    pub(crate) fn places(
        &self,
        me: Place,
        mates: Vec<[f32; 3]>,
        find: impl Fn(&str) -> Option<Place>,
    ) -> Result<Places, String> {
        let keys = self
            .keys()
            .into_iter()
            .map(|key| {
                let place =
                    find(key).ok_or_else(|| format!("blackboard key {key:?} holds no place"))?;
                Ok((key.to_owned(), place))
            })
            .collect::<Result<_, String>>()?;
        Ok(Places { me, keys, mates })
    }

    /// The candidate points, in order.
    pub fn points(&self, places: &Places) -> Vec<Vec3> {
        self.generator.points(places)
    }

    /// Judges point `index`: its filters cheapest first, then its scores.
    pub fn judge(
        &self,
        index: u32,
        point: Vec3,
        places: &Places,
        level: &Level<'_>,
    ) -> JudgedPoint {
        let mut judge = Judge {
            point,
            island: None,
            places,
            level,
        };
        let outcome = self.score(&mut judge);
        let position = judge.point.to_array();
        let (score, measures, dropped) = match outcome {
            Ok((score, measures)) => (score, measures, None),
            Err(why) => (0.0, Vec::new(), Some(why)),
        };
        JudgedPoint {
            index,
            position,
            score,
            measures,
            dropped,
        }
    }

    fn score(&self, judge: &mut Judge<'_>) -> Result<(f32, Vec<f32>), String> {
        if self.on_navmesh || self.generator.needs_navmesh() {
            judge.snap()?;
        }
        let hidden = self.generator.hidden_from();
        let mut filters: Vec<&Filter> = self.filters.iter().chain(&hidden).collect();
        filters.sort_by_key(|f| f.cost());
        for filter in filters {
            judge.keep(filter)?;
        }
        let measures: Vec<f32> = self
            .scores
            .iter()
            .map(|s| judge.measure(&s.measure))
            .collect::<Result<_, _>>()?;
        let score = combine(self.scores.iter().zip(&measures).map(|(s, value)| {
            let (zero, one) = s.range;
            s.curve
                .eval(((value - zero) / (one - zero)).clamp(0.0, 1.0))
        }));
        match score > 0.0 {
            true => Ok((score, measures)),
            false => Err("scored 0".into()),
        }
    }
}

impl Generator {
    fn around(&self) -> &Subject {
        match self {
            Self::Ring { around, .. }
            | Self::Grid { around, .. }
            | Self::NavPoints { around, .. }
            | Self::HiddenFrom { around, .. } => around,
        }
    }

    fn subjects(&self) -> Vec<&Subject> {
        match self {
            Self::HiddenFrom { around, from, .. } => vec![around, from],
            _ => vec![self.around()],
        }
    }

    fn needs_navmesh(&self) -> bool {
        matches!(self, Self::NavPoints { .. } | Self::HiddenFrom { .. })
    }

    /// The filter `HiddenFrom` stands for.
    fn hidden_from(&self) -> Option<Filter> {
        match self {
            Self::HiddenFrom {
                from, eye_height, ..
            } => Some(Filter::HiddenFrom {
                from: from.clone(),
                eye_height: *eye_height,
            }),
            _ => None,
        }
    }

    fn validate(&self) -> Result<(), String> {
        let positive = |name: &str, v: f32| match v.is_finite() && v > 0.0 {
            true => Ok(()),
            false => Err(format!("the generator's {name} must be above 0, not {v}")),
        };
        let points = match self {
            Self::Ring { radii, count, .. } => {
                for r in radii {
                    positive("radii", *r)?;
                }
                radii.len().saturating_mul(*count as usize)
            }
            Self::Grid {
                half_extent: reach,
                spacing,
                ..
            }
            | Self::NavPoints {
                radius: reach,
                spacing,
                ..
            }
            | Self::HiddenFrom {
                radius: reach,
                spacing,
                ..
            } => {
                positive("size", *reach)?;
                positive("spacing", *spacing)?;
                let side = steps(*reach, *spacing).saturating_mul(2).saturating_add(1);
                side.saturating_mul(side)
            }
        };
        match points {
            0 => Err("the generator makes no points".into()),
            n if n > MAX_POINTS => Err(format!(
                "the generator makes {n} points; the most is {MAX_POINTS}"
            )),
            _ => Ok(()),
        }
    }

    fn points(&self, places: &Places) -> Vec<Vec3> {
        let Some(center) = places.get(self.around()).map(Place::at) else {
            return Vec::new();
        };
        match self {
            Self::Ring { radii, count, .. } => radii
                .iter()
                .flat_map(|r| {
                    let step = std::f32::consts::TAU / *count as f32;
                    (0..*count).map(move |k| on_circle(center, *r, k as f32 * step))
                })
                .collect(),
            Self::Grid {
                half_extent,
                spacing,
                ..
            } => grid(center, *half_extent, *spacing),
            Self::NavPoints {
                radius, spacing, ..
            }
            | Self::HiddenFrom {
                radius, spacing, ..
            } => {
                let mut points = grid(center, *radius, *spacing);
                points.retain(|p| p.distance(center) <= *radius + 1e-4);
                points
            }
        }
    }
}

/// The point at `angle` on a circle (0: world +Z, turning toward +X).
pub(crate) fn on_circle(center: Vec3, radius: f32, angle: f32) -> Vec3 {
    center + Vec3::new(portable::sinf(angle), 0.0, portable::cosf(angle)) * radius
}

/// Whole steps of `spacing` that fit in `reach`.
fn steps(reach: f32, spacing: f32) -> usize {
    (reach / spacing + 1e-4).floor() as usize
}

fn grid(center: Vec3, reach: f32, spacing: f32) -> Vec<Vec3> {
    let n = steps(reach, spacing) as i32;
    (-n..=n)
        .flat_map(|z| (-n..=n).map(move |x| (x, z)))
        .map(|(x, z)| center + Vec3::new(x as f32, 0.0, z as f32) * spacing)
        .collect()
}

impl Measure {
    fn subject(&self) -> Option<&Subject> {
        match self {
            Self::Distance(s) | Self::Angle(s) | Self::Sight { from: s, .. } => Some(s),
            Self::PathLength | Self::NearestMate => None,
        }
    }

    /// Cheap (0), a ray (1), a path (2).
    fn cost(&self) -> u8 {
        match self {
            Self::Distance(_) | Self::Angle(_) | Self::NearestMate => 0,
            Self::Sight { .. } => 1,
            Self::PathLength => 2,
        }
    }
}

impl Filter {
    fn subject(&self) -> Option<&Subject> {
        match self {
            Self::Within { measure, .. } => measure.subject(),
            Self::SeenBy { from, .. } | Self::HiddenFrom { from, .. } => Some(from),
            Self::Reachable => None,
        }
    }

    fn cost(&self) -> u8 {
        match self {
            Self::Within { measure, .. } => measure.cost(),
            Self::SeenBy { .. } | Self::HiddenFrom { .. } => 1,
            Self::Reachable => 0,
        }
    }
}

/// One point being judged.
struct Judge<'a> {
    point: Vec3,
    /// Its navmesh island, once snapped.
    island: Option<u32>,
    places: &'a Places,
    level: &'a Level<'a>,
}

impl Judge<'_> {
    /// Moves the point onto the asker's navmesh.
    fn snap(&mut self) -> Result<(), String> {
        if !self.level.has_navmesh {
            return Ok(());
        }
        let mesh = self.level.mesh.ok_or("the asker is off the navmesh")?;
        let found = mesh
            .nearest_point_within(self.point, SNAP)
            .ok_or("off the navmesh")?;
        self.point = found.position;
        self.island = Some(found.island);
        Ok(())
    }

    fn keep(&mut self, filter: &Filter) -> Result<(), String> {
        let (measure, kept, why) = match filter {
            Filter::Within { measure, min, max } => {
                let value = self.measure(measure)?;
                let kept = min.is_none_or(|m| value >= m) && max.is_none_or(|m| value <= m);
                (Some(value), kept, format!("{measure:?}"))
            }
            Filter::SeenBy { from, eye_height } => {
                (None, self.seen(from, *eye_height)?, "out of sight".into())
            }
            Filter::HiddenFrom { from, eye_height } => (
                None,
                !self.seen(from, *eye_height)?,
                "in plain sight".into(),
            ),
            Filter::Reachable => (None, self.reachable()?, "unreachable".into()),
        };
        match (kept, measure) {
            (true, _) => Ok(()),
            (false, Some(value)) => Err(format!("{why} is {value:.2}")),
            (false, None) => Err(why),
        }
    }

    fn place(&self, subject: &Subject) -> Result<&Place, String> {
        self.places
            .get(subject)
            .ok_or_else(|| format!("{subject:?} holds no place"))
    }

    fn measure(&self, measure: &Measure) -> Result<f32, String> {
        match measure {
            Measure::Distance(to) => Ok(self.point.distance(self.place(to)?.at())),
            Measure::Angle(of) => self.angle(of),
            Measure::PathLength => self.path_length(),
            Measure::NearestMate => {
                let mates = self.places.mates.iter();
                Ok(mates
                    .map(|m| self.point.distance(Vec3::from_array(*m)))
                    .fold(ALONE, f32::min))
            }
            Measure::Sight { from, eye_height } => {
                Ok(f32::from(u8::from(self.seen(from, *eye_height)?)))
            }
        }
    }

    fn angle(&self, of: &Subject) -> Result<f32, String> {
        let place = self.place(of)?;
        let facing = place
            .facing
            .ok_or_else(|| format!("{of:?} is a point and faces nowhere"))?;
        let to = self.point - place.at();
        let cross = facing[0] * to.z - facing[2] * to.x;
        let dot = facing[0] * to.x + facing[2] * to.z;
        Ok(portable::atan2f(cross.abs(), dot).to_degrees())
    }

    fn seen(&self, from: &Subject, eye_height: f32) -> Result<bool, String> {
        let place = self.place(from)?;
        let eyes = place.at() + Vec3::Y * eye_height;
        let to = self.point + Vec3::Y * eye_height - eyes;
        let distance = to.length();
        // From the point, so a ray that starts inside the subject's own body isn't stopped by it.
        let start = eyes + to;
        Ok(distance < 1e-4
            || !blocked(
                self.level.physics,
                start,
                -to / distance,
                distance,
                place.entity,
            ))
    }

    /// The asker's navmesh, for tests that need one.
    fn mesh(&self) -> Result<&NavMesh, String> {
        self.level.mesh.ok_or_else(|| "no navmesh here".to_owned())
    }

    fn reachable(&self) -> Result<bool, String> {
        let mesh = self.mesh()?;
        let island = |at| mesh.nearest_point(at).map(|p| p.island);
        let there = self.island.or_else(|| island(self.point));
        Ok(there.is_some() && there == island(self.places.me.at()))
    }

    fn path_length(&self) -> Result<f32, String> {
        match self.mesh()?.path(self.places.me.at(), self.point) {
            Ok(path) if !path.partial => Ok(path.length),
            _ => Err("unreachable".into()),
        }
    }
}
