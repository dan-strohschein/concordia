//! `crowd.groups` forms and leads groups; `crowd.join` gives members their group's path.

use std::collections::{BTreeMap, BTreeSet};

use concordia_core::id::{EntityId, name_based};
use concordia_core::math::Vec3;
use concordia_core::quick_hash::QuickMap;
use concordia_nav::{
    CrowdAgent, CrowdGroup, CrowdMember, CrowdMind, NavAgent, NavAgentState, NavArrived, NavMeshes,
    NavStatus,
};
use concordia_scene::builtin::Transform;
use concordia_terra::{SystemCtx, View, With, Without};
use concordia_terra_sim::TemplateLibrary;
use uuid::Uuid;

use super::{CHUNK, mesh_of};
use crate::group::{by_place, join, middle};
use crate::steer::flat;

/// The namespace of group ids, so a group's id comes from its first member's.
const GROUP_IDS: Uuid = Uuid::from_u128(0x6d37_0c70_9b1e_4a52_8f0d_2c41_77e5_a0b3);

/// A new agent joins a group with room whose middle is within this, in meters.
const JOIN_RANGE: f32 = 20.0;

/// The groups' share of settled members at which the group has arrived: 4 in 5, so a straggler or
/// one stuck in the press doesn't keep the mind waiting.
const ARRIVED: (u32, u32) = (4, 5);

/// A group looks at its members once in this many ticks (a mind needs no more; 16 Hz at 60).
const LOOK_EVERY: u64 = 4;

/// A group as its members see it.
struct Lead {
    /// It looks at its members this tick.
    looks: bool,
    id: EntityId,
    target: Option<Vec3>,
    /// Where its planned path to the target ends.
    end: Option<Vec3>,
    speed: f32,
    mind: CrowdMind,
    middle: Vec3,
    members: u32,
}

/// What one member is doing.
struct Report {
    group: u32,
    at: Vec3,
    settled: bool,
}

/// `crowd.groups`: groups new agents, sends members where their group goes, keeps each group in
/// the middle of its members and tells it when they arrived.
pub(crate) fn groups_step(
    view: &mut View<'_>,
    ctx: &SystemCtx<'_>,
    unknown: &mut BTreeSet<String>,
) {
    dismiss(view);
    let leads = leads(view, ctx.tick.0);
    let index: QuickMap<EntityId, u32> = leads.iter().zip(0..).map(|(l, i)| (l.id, i)).collect();
    gather_new(view, &leads, unknown);
    let reports = send(view, ctx, &leads, &index);
    lead(view, &leads, &index, &reports);
}

/// Takes agents whose `CrowdMind` was removed out of their groups.
fn dismiss(view: &mut View<'_>) {
    let mut left = Vec::new();
    if let Ok(query) = view.query_filtered::<&CrowdMember, Without<CrowdMind>>() {
        query.for_each(|id, _| left.push(id));
    }
    if let Ok(commands) = view.commands() {
        left.into_iter()
            .for_each(|id| commands.remove::<CrowdMember>(id));
    }
}

/// `state` is for the target `agent` has now (within its arrival distance, as `nav.plan` judges).
fn planned(agent: &NavAgent, state: &NavAgentState) -> bool {
    let (Some(target), Some(planned)) = (agent.target, state.planned_for) else {
        return false;
    };
    agent.near(planned, target, agent.target_desired_distance)
}

/// Every group, by id.
fn leads(view: &mut View<'_>, tick: u64) -> Vec<Lead> {
    let mut out = Vec::new();
    type Group<'a> = (
        &'a CrowdGroup,
        &'a NavAgent,
        &'a NavAgentState,
        &'a Transform,
    );
    if let Ok(query) = view.query::<Group<'_>>() {
        query.for_each(|id, (group, agent, state, t)| {
            let moving = state.status == NavStatus::Moving && planned(agent, state);
            out.push(Lead {
                looks: false,
                id,
                target: agent.target,
                end: state.waypoints.last().copied().filter(|_| moving),
                speed: agent.max_speed,
                mind: group.mind.clone(),
                middle: t.translation,
                members: group.members,
            });
        });
    }
    out.sort_by_key(|l| l.id);
    for (lead, turn) in out.iter_mut().zip(tick..) {
        lead.looks = turn % LOOK_EVERY == 0;
    }
    out
}

/// Puts agents without a group in one near them with room, and groups the rest by place.
fn gather_new(view: &mut View<'_>, leads: &[Lead], unknown: &mut BTreeSet<String>) {
    type Agent<'a> = (&'a CrowdMind, &'a Transform);
    let mut new: BTreeMap<(String, u32), Vec<(EntityId, Vec3)>> = BTreeMap::new();
    if let Ok(query) = view.query_filtered::<Agent<'_>, (Without<CrowdMember>, With<CrowdAgent>)>()
    {
        query.for_each(|id, (mind, t)| {
            let key = (mind.template.clone(), mind.group_size);
            new.entry(key).or_default().push((id, t.translation));
        });
    }
    for ((template, group_size), mut agents) in new {
        let mind = CrowdMind {
            template,
            group_size,
        };
        agents.sort_by_key(|(id, _)| *id);
        join_groups(view, leads, &mind, &mut agents);
        form(view, &mind, &mut agents, unknown);
    }
}

/// Moves agents out of `agents` into the nearest group of their mind with room, if one is near.
fn join_groups(
    view: &mut View<'_>,
    leads: &[Lead],
    mind: &CrowdMind,
    agents: &mut Vec<(EntityId, Vec3)>,
) {
    let mut open: Vec<(&Lead, u32)> = leads
        .iter()
        .filter(|l| l.mind == *mind && l.members < mind.group_size)
        .map(|l| (l, mind.group_size - l.members))
        .collect();
    let Ok(commands) = view.commands() else {
        return;
    };
    agents.retain(|(id, at)| {
        let away = |l: &Lead| flat(l.middle - *at).length_squared();
        let near = open
            .iter_mut()
            .filter(|(l, room)| *room > 0 && away(l) <= JOIN_RANGE * JOIN_RANGE)
            .min_by(|(a, _), (b, _)| away(a).total_cmp(&away(b)));
        let Some((lead, room)) = near else {
            return true;
        };
        *room -= 1;
        let member = CrowdMember {
            group: lead.id,
            place: flat(*at - lead.middle),
            alone: false,
        };
        commands.insert(*id, member);
        false
    });
}

/// Spawns a group from `mind`'s template for each patch of `agents`.
fn form(
    view: &mut View<'_>,
    mind: &CrowdMind,
    agents: &mut [(EntityId, Vec3)],
    unknown: &mut BTreeSet<String>,
) {
    let library = view
        .resource::<TemplateLibrary>()
        .cloned()
        .unwrap_or_default();
    let template = library.0.get(&mind.template);
    if template.is_none() && !mind.template.is_empty() && unknown.insert(mind.template.clone()) {
        tracing::error!(
            target: "concordia::crowd", template = %mind.template,
            "CrowdMind names a template that doesn't exist; its groups have no brain"
        );
    }
    let walkers = agents_of(view, agents);
    let Ok(commands) = view.commands() else {
        return;
    };
    let mut members = Vec::with_capacity(agents.len());
    for group in by_place(agents, mind.group_size) {
        let first = group[0].0;
        let Ok(id) = name_based::<EntityId>(GROUP_IDS, first.as_uuid().as_bytes()) else {
            continue;
        };
        let at = middle(group.iter().map(|(_, at)| *at));
        let entity = commands.spawn_with(id);
        if let Some(template) = template {
            template.record_onto(commands, entity);
            // A mind walks nowhere itself, even one made from a walker's template.
            commands.remove::<CrowdAgent>(entity);
            commands.remove::<CrowdMind>(entity);
        }
        commands.insert(
            entity,
            Transform {
                translation: at,
                ..Transform::default()
            },
        );
        commands.insert(
            entity,
            NavAgent {
                target: None,
                ..walkers.get(&first).cloned().unwrap_or_default()
            },
        );
        // With its state from the start, its members find it the tick after.
        commands.insert(entity, NavAgentState::default());
        commands.insert(
            entity,
            CrowdGroup {
                mind: mind.clone(),
                members: group.len() as u32,
            },
        );
        members.extend(group.iter().map(|(member, place)| {
            let of = CrowdMember {
                group: id,
                place: flat(*place - at),
                alone: false,
            };
            (*member, of)
        }));
    }
    // In id order, so their rows stay in the order most steps want.
    members.sort_unstable_by_key(|(id, _)| *id);
    for (id, member) in members {
        commands.insert(id, member);
    }
}

/// The `NavAgent`s of `agents`.
fn agents_of(view: &mut View<'_>, agents: &[(EntityId, Vec3)]) -> BTreeMap<EntityId, NavAgent> {
    let ids: Vec<EntityId> = agents.iter().map(|(id, _)| *id).collect();
    let mut out = BTreeMap::new();
    if let Ok(query) = view.query::<&NavAgent>() {
        query.for_each_of(&ids, |id, agent| {
            out.insert(id, agent.clone());
        });
    }
    out
}

/// Gives every member its group's orders, and returns what those of the groups that look are doing. A member of a group that
/// is gone is free to be grouped again.
fn send(
    view: &mut View<'_>,
    ctx: &SystemCtx<'_>,
    leads: &[Lead],
    index: &QuickMap<EntityId, u32>,
) -> Vec<Report> {
    type Member<'a> = (
        &'a Transform,
        &'a NavAgentState,
        &'a mut CrowdMember,
        &'a mut NavAgent,
    );
    let Ok(query) = view.query_filtered::<Member<'_>, With<CrowdMind>>() else {
        return Vec::new();
    };
    let reports = query.par_gather(ctx.jobs, CHUNK, |out, id, (t, state, member, agent)| {
        let Some(&group) = index.get(&member.group) else {
            out.push((Some(id), None));
            return;
        };
        let lead = &leads[group as usize];
        let target = lead.target.map(|goal| goal + member.place);
        if agent.target != target {
            agent.target = target;
            member.alone = false;
        }
        if agent.max_speed != lead.speed {
            agent.max_speed = lead.speed;
        }
        if !lead.looks {
            return;
        }
        let over = matches!(state.status, NavStatus::Arrived | NavStatus::Failed);
        // In the patch the group fills round the end: against a wall, not everyone gets a place.
        let patch = member.place.length() + agent.target_desired_distance;
        let inside = lead.end.is_some_and(|end| {
            let off = end - t.translation;
            flat(off).length() <= patch && off.y.abs() <= agent.height
        });
        out.push((
            None,
            Some(Report {
                group,
                at: t.translation,
                settled: inside || (over && planned(agent, state)),
            }),
        ));
    });
    let mut kept = Vec::with_capacity(reports.len());
    if let Ok(commands) = view.commands() {
        for (orphan, report) in reports {
            orphan
                .into_iter()
                .for_each(|id| commands.remove::<CrowdMember>(id));
            kept.extend(report);
        }
    }
    kept
}

/// Moves each group to the middle of its members, raises its arrival, and removes empty groups.
fn lead(view: &mut View<'_>, leads: &[Lead], index: &QuickMap<EntityId, u32>, reports: &[Report]) {
    let mut tallies = vec![(Vec3::ZERO, 0u32, 0u32); leads.len()];
    for report in reports {
        let (sum, members, settled) = &mut tallies[report.group as usize];
        *sum += report.at;
        *members += 1;
        *settled += u32::from(report.settled);
    }
    let (mut empty, mut arrived) = (Vec::new(), Vec::new());
    type Group<'a> = (&'a mut CrowdGroup, &'a mut Transform, &'a mut NavAgentState);
    if let Ok(query) = view.query::<Group<'_>>() {
        query.for_each(|id, (group, t, state)| {
            let Some(&i) = index.get(&id).filter(|i| leads[**i as usize].looks) else {
                return;
            };
            let (sum, members, settled) = tallies[i as usize];
            group.members = members;
            if members == 0 {
                empty.push(id);
                return;
            }
            t.translation = sum / members as f32;
            let there = settled * ARRIVED.1 >= members * ARRIVED.0;
            let lead = &leads[i as usize];
            if let (Some(target), Some(_), true) = (lead.target, lead.end, there) {
                state.status = NavStatus::Arrived;
                let signal = NavArrived {
                    target,
                    position: t.translation,
                    partial: state.partial,
                };
                arrived.push((id, signal));
            }
        });
    }
    if let Ok(commands) = view.commands() {
        empty.into_iter().for_each(|id| commands.despawn(id));
        arrived
            .into_iter()
            .for_each(|(id, signal)| commands.signal(id, signal));
    }
}

/// `crowd.join`: members waiting for a path get their group's, joined at both ends; one that
/// can't reach it is marked `alone`, and `nav.plan` plans for it. They fail with their group.
pub(crate) fn join_step(view: &mut View<'_>, ctx: &SystemCtx<'_>) {
    let meshes = view.resource::<NavMeshes>().cloned().unwrap_or_default();
    let mut paths: QuickMap<EntityId, NavAgentState> = QuickMap::default();
    if let Ok(query) = view.query_filtered::<(&NavAgent, &NavAgentState), With<CrowdGroup>>() {
        query.for_each(|id, (agent, state)| {
            if planned(agent, state) && state.status != NavStatus::Waiting {
                paths.insert(id, state.clone());
            }
        });
    }
    if paths.is_empty() {
        return;
    }
    type Member<'a> = (
        &'a mut CrowdMember,
        &'a NavAgent,
        &'a Transform,
        &'a mut NavAgentState,
    );
    let Ok(query) = view.query_filtered::<Member<'_>, With<CrowdAgent>>() else {
        return;
    };
    query.par_for_each(ctx.jobs, CHUNK, |_, (member, agent, t, state)| {
        if state.status != NavStatus::Waiting || member.alone {
            return;
        }
        let Some(path) = paths.get(&member.group) else {
            return;
        };
        if path.status == NavStatus::Failed {
            state.status = NavStatus::Failed;
            state.planned_for = agent.target;
            state.waypoints.clear();
            return;
        }
        let joined = mesh_of(&meshes, path)
            .filter(|_| state.volume == path.volume)
            .zip(state.corridor.first().copied())
            .and_then(|(mesh, poly)| join(mesh, path, (t.translation, poly), member.place));
        let Some(joined) = joined else {
            member.alone = true;
            return;
        };
        state.status = NavStatus::Moving;
        state.planned_for = agent.target;
        state.waypoints = vec![t.translation, joined.end];
        state.next = 1;
        state.partial = path.partial;
        state.corridor = joined.corridor;
    });
}
