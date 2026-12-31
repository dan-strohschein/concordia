# ADR-0566: World partition
- Status: Proposed (M24 24.6, the author's decisions 2026-12-30)
- Date: 2026-12-30
- Builds on: ADR-0450 (level streaming), ADR-0009 (canonical scenes), ADR-0460 (server authority), ADR-0565 (terrain)

## Context
Scenes load whole. Worlds larger than memory need pieces that come and go. The engine is for any kind of 3D game, so distance, far view and what happens to places left behind differ from game to game. The author chose worlds up to 16 km, an automatic grid with rooms marked by hand, both kinds of far view, and both reset and remember, with reset as the default.

## Decision
1. **A partitioned world is a folder of text scenes**, one per grid cell, with one for what is always loaded.
2. **Loading is simulation state.** A cell joins a fixed number of ticks after it is asked for, a counted number of entities per tick. A late disk makes the game wait.
3. **Pictures load apart from the simulation**, by priority and within a memory budget.
4. **Rooms** are regions marked by hand that load whole.
5. **Places left behind reset by default.** A world, region or entity can be remembered instead, as a difference from the authored cell.
6. **The far view is a setting:** land, landmarks, automatic stand-ins or all of them.
7. **It extends ADR-0450.** Modules get hooks for cells that join and leave, and whole-scene streaming uses them too.

## Alternatives
- **Joining cells as soon as they are read:** faster, but replays and servers would disagree.
- **One file per entity:** the fewest merge conflicts, but tens of thousands of files and hard to read.
- **64-bit positions now:** needed past about 16 km, and touches almost every crate. Still in the backlog.

## Consequences
- Every module must cope with entities that come and go in groups.
- References across cells can be empty, and tools report them.
- Merged far meshes move from the backlog into M24. Data layers stay there.
