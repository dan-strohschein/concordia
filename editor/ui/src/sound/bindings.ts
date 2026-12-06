// Which engine events sound which cue. Agent commits are rate-limited; everything else plays.
import { agentRole } from "../studio/studio";
import type { CueName } from "./cues";

/** At most one agent-commit cue per this many ms. */
export const COMMIT_GAP_MS = 2000;

type Event = Record<string, unknown> & { topic: string };

const byAgent = (e: Event) => typeof e["actor"] === "string" && agentRole(e["actor"]) !== undefined;

/** The status a `task_changed` event moved to, if it changed status. */
function newStatus(e: Event): string | undefined {
  const changes = e["changes"];
  if (typeof changes !== "object" || changes === null) return undefined;
  const status = (changes as Record<string, unknown>)["status"];
  return Array.isArray(status) && typeof status[1] === "string" ? status[1] : undefined;
}

function cueFor(e: Event): CueName | undefined {
  if (e.topic === "edit") return byAgent(e) ? "commit" : undefined;
  if (e.topic === "sim") return e["method"] === "sim.play" ? "play" : e["method"] === "sim.stop" ? "stop" : undefined;
  if (e.topic !== "studio") return undefined;
  if (e["kind"] === "question_escalated") return "escalate";
  if (e["kind"] === "task_review") return e["approved"] === true ? "confirm" : undefined;
  if (e["kind"] !== "task_changed") return undefined;
  const status = newStatus(e);
  if (status === "done") return "confirm";
  return status === "in_progress" && byAgent(e) ? "agent" : undefined;
}

export class SoundBindings {
  private lastCommit = Number.NEGATIVE_INFINITY;

  constructor(
    private readonly play: (cue: CueName) => void,
    private readonly now: () => number,
  ) {}

  /** Sounds the cue for an engine event, if it has one. */
  event(e: Event): void {
    const cue = cueFor(e);
    if (cue === undefined) return;
    if (cue === "commit") {
      const t = this.now();
      if (t - this.lastCommit < COMMIT_GAP_MS) return;
      this.lastCommit = t;
    }
    this.play(cue);
  }

  /** Sounds a call of the crew's that the engine refused. */
  refused(): void {
    this.play("refused");
  }
}
