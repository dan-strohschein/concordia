//! Groups (M23a 23a.3, ADR-0300): actors that act together share a noticeboard (the group entity's
//! `ai.Blackboard`) and the roles the group hands out. Nothing is shared unless a brain shares it.

use std::collections::{BTreeMap, BTreeSet};

use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use concordia_scene::builtin::Transform;
use concordia_terra::{Phase, Schedule, View, Without, processor};
use serde::{Deserialize, Serialize};

use crate::agent::{PREPARE, thinking};
use crate::engine::THINK;
use crate::{Agent, BbType, BbValue, Blackboard, Brain};

/// The `ai.groups` processor's name.
pub const GROUPS: &str = "ai.groups";

/// Blackboard keys that begin with this show a member its group: `group.<key>` from the
/// noticeboard, `group.role` (Text) and `group.size` (Int).
pub const GROUP_PREFIX: &str = "group.";

/// What happens to a role whose holder is gone, switched off or has left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.WhenLost")]
pub enum WhenLost {
    /// The member without a role nearest to where the holder was takes it.
    #[default]
    PassOn,
    /// Nobody gets it, unless the game sets a member's `role` itself.
    StayVacant,
}

/// A role a group hands out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
#[reflect(name = "ai.Role")]
pub struct Role {
    /// How many members have it.
    pub count: u32,
    /// What happens when one of them is lost.
    pub when_lost: WhenLost,
}

impl Default for Role {
    fn default() -> Self {
        Self {
            count: 1,
            when_lost: WhenLost::PassOn,
        }
    }
}

/// A group of actors. Its noticeboard is the same entity's `ai.Blackboard`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Group", category = "AI", default)]
#[serde(default)]
pub struct Group {
    /// The noticeboard's keys and their types.
    pub keys: BTreeMap<String, BbType>,
    /// The roles, by name.
    pub roles: BTreeMap<String, Role>,
}

/// Puts an actor in a group.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Member", category = "AI", default)]
#[serde(default)]
pub struct Member {
    /// The entity with the `ai.Group`.
    pub group: Option<EntityId>,
    /// Its role: handed out by the group, or set by the game.
    pub role: Option<String>,
}

/// One place for a holder of a role.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.RoleSlot")]
pub struct RoleSlot {
    /// Who has it.
    pub holder: Option<EntityId>,
    /// Where its last holder was.
    pub last_at: Option<[f32; 3]>,
    /// Lost, and not to be handed out again.
    pub vacant: bool,
}

/// Who holds a group's roles (added by `ai.groups`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.GroupRoles", category = "AI", default)]
pub struct GroupRoles {
    /// Slots by role.
    pub slots: BTreeMap<String, Vec<RoleSlot>>,
}

/// Adds `ai.groups` to `PostPhysics`, after `ai.prepare` and before `ai.think`.
pub(crate) fn add_groups(schedule: &mut Schedule) {
    schedule.add_processor(
        processor(GROUPS, Phase::PostPhysics)
            .reads::<Group>()
            .reads::<Transform>()
            .reads::<Agent>()
            .reads::<Brain>()
            .writes::<Member>()
            .writes::<GroupRoles>()
            .writes::<Blackboard>()
            .after(PREPARE)
            .before(THINK)
            .server_only()
            .run(|view: &mut View<'_>, _| run_groups(view)),
    );
}

/// The other members of `id`'s group, in entity order.
pub(crate) fn mates(
    id: EntityId,
    members: &BTreeMap<EntityId, Member>,
) -> impl Iterator<Item = EntityId> + '_ {
    let group = members.get(&id).and_then(|m| m.group);
    members
        .iter()
        .filter(move |(other, m)| **other != id && group.is_some() && m.group == group)
        .map(|(other, _)| *other)
}

fn run_groups(view: &mut View<'_>) {
    set_up_boards(view);
    let mut before: BTreeMap<EntityId, Member> = BTreeMap::new();
    if let Ok(q) = view.query::<&Member>() {
        q.for_each(|id, m| {
            before.insert(id, m.clone());
        });
    }
    if before.is_empty() {
        return;
    }
    let mut members = before.clone();
    for m in members.values_mut() {
        if m.group.is_some_and(|g| !view.contains(g)) {
            *m = Member::default();
        }
    }
    hand_out_roles(view, &mut members);
    show_boards(view, &members);
    members.retain(|id, m| before.get(id) != Some(m));
    let changed: Vec<EntityId> = members.keys().copied().collect();
    if let Ok(q) = view.query::<&mut Member>() {
        q.for_each_of(&changed, |id, m| {
            if let Some(new) = members.remove(&id) {
                *m = new;
            }
        });
    }
}

/// Gives a new group its noticeboard and role slots.
fn set_up_boards(view: &mut View<'_>) {
    let mut boards = Vec::new();
    if let Ok(q) = view.query_filtered::<&Group, Without<Blackboard>>() {
        q.for_each(|id, g| boards.push((id, g.keys.clone())));
    }
    let mut roles = Vec::new();
    if let Ok(q) = view.query_filtered::<&Group, Without<GroupRoles>>() {
        q.for_each(|id, g| {
            if !g.roles.is_empty() {
                roles.push(id);
            }
        });
    }
    if let Ok(commands) = view.commands() {
        for (id, keys) in boards {
            commands.insert(id, Blackboard::with_keys(keys));
        }
        for id in roles {
            commands.insert(id, GroupRoles::default());
        }
    }
}

/// Settles every group's roles. Only actors that think can have one.
fn hand_out_roles(view: &mut View<'_>, members: &mut BTreeMap<EntityId, Member>) {
    let mut groups: BTreeMap<EntityId, (Group, GroupRoles)> = BTreeMap::new();
    if let Ok(q) = view.query::<(&Group, &GroupRoles)>() {
        q.for_each(|id, (g, r)| {
            groups.insert(id, (g.clone(), r.clone()));
        });
    }
    if groups.is_empty() {
        return;
    }
    let able = thinking(view);
    let ids: Vec<EntityId> = members.keys().copied().collect();
    let mut at: BTreeMap<EntityId, Vec3> = BTreeMap::new();
    if let Ok(q) = view.query::<&Transform>() {
        q.for_each_of(&ids, |id, t| {
            at.insert(id, t.translation);
        });
    }
    for (group, (settings, roles)) in &mut groups {
        settle_roles(*group, settings, roles, members, &able, &at);
    }
    if let Ok(q) = view.query::<&mut GroupRoles>() {
        q.for_each(|id, r| {
            if let Some((_, new)) = groups.remove(&id)
                && new != *r
            {
                *r = new;
            }
        });
    }
}

/// One group: frees lost roles, notes those the game set, then fills what is open.
fn settle_roles(
    group: EntityId,
    settings: &Group,
    roles: &mut GroupRoles,
    members: &mut BTreeMap<EntityId, Member>,
    able: &BTreeSet<EntityId>,
    at: &BTreeMap<EntityId, Vec3>,
) {
    roles
        .slots
        .retain(|name, _| settings.roles.contains_key(name));
    for (name, role) in &settings.roles {
        let slots = roles.slots.entry(name.clone()).or_default();
        for slot in slots.drain((role.count as usize).min(slots.len())..) {
            drop_role(slot.holder, group, name, members);
        }
        slots.resize_with(role.count as usize, RoleSlot::default);
        for slot in slots {
            let Some(holder) = slot.holder else { continue };
            let still = able.contains(&holder)
                && members
                    .get(&holder)
                    .is_some_and(|m| m.group == Some(group) && m.role.as_ref() == Some(name));
            if still {
                slot.last_at = at.get(&holder).map(|p| p.to_array()).or(slot.last_at);
            } else {
                drop_role(Some(holder), group, name, members);
                slot.holder = None;
                slot.vacant = role.when_lost == WhenLost::StayVacant;
            }
        }
    }
    let mut free = Vec::new();
    for (id, m) in members.iter() {
        if m.group != Some(group) || !able.contains(id) {
            continue;
        }
        let Some(name) = &m.role else {
            free.push(*id);
            continue;
        };
        if let Some(slots) = roles.slots.get_mut(name)
            && slots.iter().all(|s| s.holder != Some(*id))
            && let Some(slot) = slots.iter_mut().find(|s| s.holder.is_none())
        {
            slot.holder = Some(*id);
            slot.vacant = false;
        }
    }
    for (name, slots) in &mut roles.slots {
        for slot in slots.iter_mut().filter(|s| s.holder.is_none() && !s.vacant) {
            let near = |id: &EntityId| match (slot.last_at, at.get(id)) {
                (Some(a), Some(b)) => Vec3::from_array(a).distance(*b),
                _ => 0.0,
            };
            let Some(next) =
                (0..free.len()).min_by(|a, b| near(&free[*a]).total_cmp(&near(&free[*b])))
            else {
                return;
            };
            let id = free.remove(next);
            slot.holder = Some(id);
            if let Some(m) = members.get_mut(&id) {
                m.role = Some(name.clone());
            }
        }
    }
}

/// Takes role `name` from `holder`, unless it has left the group or has another role by now.
fn drop_role(
    holder: Option<EntityId>,
    group: EntityId,
    name: &str,
    members: &mut BTreeMap<EntityId, Member>,
) {
    if let Some(m) = holder.and_then(|h| members.get_mut(&h))
        && m.group == Some(group)
        && m.role.as_deref() == Some(name)
    {
        m.role = None;
    }
}

/// Copies what each member declares of its group into its own blackboard.
fn show_boards(view: &mut View<'_>, members: &BTreeMap<EntityId, Member>) {
    let mut sizes: BTreeMap<EntityId, i64> = BTreeMap::new();
    for group in members.values().filter_map(|m| m.group) {
        *sizes.entry(group).or_default() += 1;
    }
    let ids: Vec<EntityId> = sizes.keys().copied().collect();
    let mut boards: BTreeMap<EntityId, Blackboard> = BTreeMap::new();
    if let Ok(q) = view.query::<&Blackboard>() {
        q.for_each_of(&ids, |id, b| {
            boards.insert(id, b.clone());
        });
    }
    let ids: Vec<EntityId> = members.keys().copied().collect();
    if let Ok(q) = view.query::<&mut Blackboard>() {
        q.for_each_of(&ids, |id, bb| {
            let Some(member) = members.get(&id) else {
                return;
            };
            let board = member.group.and_then(|g| boards.get(&g));
            let shown: Vec<(String, BbType)> = bb
                .keys
                .iter()
                .filter(|(key, _)| key.starts_with(GROUP_PREFIX))
                .map(|(key, ty)| (key.clone(), *ty))
                .collect();
            for (key, ty) in shown {
                let value = match &key[GROUP_PREFIX.len()..] {
                    "role" => member.role.clone().map(BbValue::Text),
                    "size" => member
                        .group
                        .and_then(|g| sizes.get(&g))
                        .map(|n| BbValue::Int(*n)),
                    name => board.and_then(|b| b.get(name)).cloned(),
                };
                let value = value.filter(|v| v.ty() == Some(ty)).unwrap_or_default();
                let _ = bb.set(&key, value);
            }
        });
    }
}
