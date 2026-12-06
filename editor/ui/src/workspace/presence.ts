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

/** Whether an agent is working a task now (the board tab's dot). */
export function boardBusy(tasks: readonly { status: string; assignee: string | null }[]): boolean {
  return tasks.some((t) => t.status === "in_progress" && t.assignee !== null && agentRole(t.assignee) !== undefined);
}

/** Whether an edit event changed scene entities (the scene tab's dot). */
export function editsScene(event: { topic: string; entities?: unknown }): boolean {
  return Array.isArray(event.entities) && event.entities.length > 0;
}
