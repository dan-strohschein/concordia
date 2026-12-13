//! Built-in relevance rules: always, owner only, distance, any-of and custom closures (M22 22.1d).

use crate::{ConnectionId, Relevance, ReplicatedEntity, ReplicationError};

/// Every entity is relevant to every connection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AlwaysRelevant;

impl Relevance for AlwaysRelevant {
    fn is_relevant(&self, _: ConnectionId, _: [f32; 3], _: &ReplicatedEntity) -> bool {
        true
    }
}

/// An entity is relevant only to the connection that owns it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OwnerOnly;

impl Relevance for OwnerOnly {
    fn is_relevant(
        &self,
        connection: ConnectionId,
        _: [f32; 3],
        entity: &ReplicatedEntity,
    ) -> bool {
        entity.owner == Some(connection)
    }
}

/// An entity is relevant within `radius` of the viewer, and always to its owner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Distance {
    radius: f32,
}

impl Distance {
    /// A distance rule; errors unless `radius` is finite and above zero.
    pub fn new(radius: f32) -> Result<Self, ReplicationError> {
        if !radius.is_finite() || radius <= 0.0 {
            return Err(ReplicationError::Invalid(format!(
                "a relevance radius of {radius} is not a finite number above zero"
            )));
        }
        Ok(Self { radius })
    }

    /// The radius.
    pub fn radius(&self) -> f32 {
        self.radius
    }
}

impl Relevance for Distance {
    fn is_relevant(
        &self,
        connection: ConnectionId,
        viewer: [f32; 3],
        entity: &ReplicatedEntity,
    ) -> bool {
        if entity.owner == Some(connection) {
            return true;
        }
        let d2 = distance_squared(viewer, entity.position);
        d2.is_finite() && d2 <= self.radius * self.radius
    }

    fn radius(&self) -> Option<f32> {
        Some(self.radius)
    }
}

/// Relevant if any of the inner rules says so (an empty list is never relevant).
pub struct AnyOf {
    rules: Vec<Box<dyn Relevance>>,
}

impl AnyOf {
    /// Combines `rules`.
    pub fn new(rules: Vec<Box<dyn Relevance>>) -> Self {
        Self { rules }
    }
}

impl Relevance for AnyOf {
    fn is_relevant(
        &self,
        connection: ConnectionId,
        viewer: [f32; 3],
        entity: &ReplicatedEntity,
    ) -> bool {
        self.rules
            .iter()
            .any(|r| r.is_relevant(connection, viewer, entity))
    }

    /// The largest inner radius, only if every inner rule has one.
    fn radius(&self) -> Option<f32> {
        self.rules
            .iter()
            .map(|r| r.radius())
            .try_fold(None::<f32>, |acc, r| {
                r.map(|r| Some(acc.map_or(r, |a| a.max(r))))
            })
            .flatten()
    }
}

/// A custom rule from a closure.
pub struct CustomRelevance<F> {
    rule: F,
}

impl<F> CustomRelevance<F>
where
    F: Fn(ConnectionId, [f32; 3], &ReplicatedEntity) -> bool + Send + Sync,
{
    /// Wraps `rule`.
    pub fn new(rule: F) -> Self {
        Self { rule }
    }
}

impl<F> Relevance for CustomRelevance<F>
where
    F: Fn(ConnectionId, [f32; 3], &ReplicatedEntity) -> bool + Send + Sync,
{
    fn is_relevant(
        &self,
        connection: ConnectionId,
        viewer: [f32; 3],
        entity: &ReplicatedEntity,
    ) -> bool {
        (self.rule)(connection, viewer, entity)
    }
}

/// Squared distance between two points (non-finite if either is).
pub(crate) fn distance_squared(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    dx * dx + dy * dy + dz * dz
}
