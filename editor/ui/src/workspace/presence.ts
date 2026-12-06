// Agent presence on workspace tabs (ADR-0381): a tab shows the dot while an agent works in it.
import { agentRole } from "../studio/studio";

/** How long after an agent's last edit its tab keeps the dot. */
export const PRESENCE_MS = 8000;

/** When each tab last saw an agent edit (ms). */
export type Presence = Readonly<Record<string, number>>;

/** `seen` with tab `id` marked at `now`. */
export const markPresence = (seen: Presence, id: string, now: number): Presence => ({ ...seen, [id]: now });

/** Whether tab `id` shows the dot at `now`. */
export function present(seen: Presence, id: string, now: number): boolean {
  const at = seen[id];
  return at !== undefined && now - at < PRESENCE_MS;
}

/** Whether an engine event is an edit an agent made. */
export function isAgentEdit(event: { topic: string; actor?: unknown }): boolean {
  return event.topic === "edit" && typeof event.actor === "string" && agentRole(event.actor) !== undefined;
}

type Task = { status: string; assignee: string | null };

/** How many agents are working a task now (each counted once). */
export function workingAgents(tasks: readonly Task[]): number {
  const agents = tasks
    .filter((t) => t.status === "in_progress" && t.assignee !== null && agentRole(t.assignee) !== undefined)
    .map((t) => t.assignee);
  return new Set(agents).size;
}

/** Whether an agent is working a task now (the board tab's dot). */
export const boardBusy = (tasks: readonly Task[]): boolean => workingAgents(tasks) > 0;

/** Whether an edit event changed scene entities (the scene tab's dot). */
export function editsScene(event: { topic: string; entities?: unknown }): boolean {
  return Array.isArray(event.entities) && event.entities.length > 0;
}

/** The entity ids an agent's edit event touched (none for anyone else's). */
export function agentEntities(event: { topic: string; actor?: unknown; entities?: unknown }): string[] {
  if (!isAgentEdit(event) || !Array.isArray(event.entities)) return [];
  return event.entities.filter((e): e is string => typeof e === "string");
}
