# ADR-0163: Crowds think in groups: one mind to about a hundred agents
- Status: Accepted (M7 phase 7.7, 2026-12-31; author decision P2)
- Date: 2026-12-31
- Builds on: ADR-0077 (crowds), ADR-0300 (acting together), ADR-0063 (determinism)

## Context
100,000 crowd agents tick in under 16.7 ms, but 100,000 behavior trees and path plans don't fit beside them. The author chose (P2) groups that share one brain, formed by place, of a configurable size (default 100), while a few hundred important agents keep full brains.

## Decision
1. **A group is an entity.** It has the `CrowdGroup`, a `NavAgent` and a `Transform` in the middle of its members. Its brain is an ordinary `ai.Brain` on that entity, so behavior trees, debugging and history work unchanged, and the crowd doesn't depend on `concordia-ai`.
2. **`CrowdMind { template, group_size }` asks for it.** `crowd.groups` splits agents with equal minds into compact patches (halving the wider side at the median) and spawns each group from the template. Its id derives from its first member's, so runs agree. A later agent joins a group with room within 20 m. An agent without a `CrowdMind` keeps its own target or brain.
3. **One plan a group.** `nav.plan` plans for the group entity. `crowd.join` gives each member the group's corridor, joined at both ends by surface moves, ending at the member's place beside the target. A member that can't reach it that way plans for itself (`alone`).
4. **Arrival.** The group raises `NavArrived` when 4 in 5 members have arrived or stand within the patch it fills round the end, so a straggler or a wall doesn't stall the mind. A group looks at its members once in 4 ticks.

## Alternatives
- **Extend `ai.Group`.** It shares a noticeboard among actors that each have a brain; here the members have none.
- **A brain on one member, followed by the rest.** The group would stop or need a new leader when that agent is removed.

## Consequences
- 100,000 agents in 1,000 groups take 14.3 ms a tick on 16 threads (13.5 without groups); the brains' cost comes on top.
- Members keep their place sideways; a formation doesn't turn with its heading.
- `ai.think` reads transforms in place through Terra's new `View::lookup`, since copying 100,000 for 1,000 brains was waste.
