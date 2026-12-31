// Which docks are shown (View menu), and the window grid that results.

/** The toggleable docks, in View menu order. */
export const DOCKS = [
  "Scene",
  "FileSystem",
  "Inspector",
  "Agent Activity",
  "Team Questions",
  "Output",
  "Network",
  "Studio",
] as const;
export type Dock = (typeof DOCKS)[number];
export type DockSet = Record<Dock, boolean>;

export const ALL_DOCKS: DockSet = Object.fromEntries(DOCKS.map((d) => [d, true])) as DockSet;

/** Docks that exist only in Agent Studio projects. */
export const TEAM_DOCKS: readonly Dock[] = ["Team Questions", "Studio"];

/** Which docks the project has at all: team docks in Agent Studio projects, Network with `[net]`. */
export interface Offered {
  teamMode: boolean;
  networked: boolean;
}

/** The docks a project offers, in View menu order. */
export const offeredDocks = ({ teamMode, networked }: Offered): Dock[] =>
  DOCKS.filter((d) => (teamMode || !TEAM_DOCKS.includes(d)) && (networked || d !== "Network"));

/** The docks actually on screen. */
export function visibleDocks(shown: DockSet, offered: Offered): DockSet {
  const has = offeredDocks(offered);
  return Object.fromEntries(DOCKS.map((d) => [d, shown[d] && has.includes(d)])) as DockSet;
}

/** The window's grid tracks: side columns and the bottom panel collapse when all their docks are hidden;
 * the status bar is always the last row.
 * Graphs and the task board are workspace tabs (ADR-0381), so the bottom panel never grows for them. */
export function windowGrid(visible: DockSet): { columns: string; rows: string } {
  const left = visible.Scene || visible.FileSystem ? "250px" : "0px";
  const right = visible.Inspector || visible["Agent Activity"] || visible["Team Questions"] ? "300px" : "0px";
  const bottom = visible.Studio || visible.Network ? "220px" : visible.Output ? "140px" : "0px";
  return { columns: `${left} minmax(0, 1fr) ${right}`, rows: `30px 1fr ${bottom} 24px` };
}
