// The Studio panel (M3 phase 3.8, ADR-0083): pending approvals, Studio status and, in the desktop
// editor, the Claude Code launcher. The task board opens as a workspace tab (ADR-0381, M18 18.3).
// Shown only in Studio projects.
import { useState } from "react";

import type { EditorSession } from "../engine/session";
import { Button } from "../ui/Button";
import { Tabs } from "../ui/Tabs";
import { Approvals } from "./Approvals";
import { Launcher } from "./Launcher";
import { tauriShell } from "./launcherShell";
import type { StudioState } from "./studio";
import { StudioStatus } from "./StudioStatus";

const TABS = ["Approvals", "Status", "Claude Code"] as const;
type Tab = (typeof TABS)[number];

interface Props {
  session: EditorSession;
  studio: StudioState;
  /** Opens (or shows) the task board's workspace tab. */
  onOpenBoard: () => void;
}

export function StudioPanel({ session, studio, onOpenBoard }: Props) {
  const [tab, setTab] = useState<Tab>("Approvals");
  if (!studio.teamMode) return null;
  const pending = studio.tasks.filter((t) => t.status === "in_review").length;
  const label = (t: Tab) => (t === "Approvals" && pending > 0 ? `Approvals (${pending})` : t);
  return (
    <section aria-label="Studio panel" style={{ display: "flex", flexDirection: "column", height: "100%" }}>
      <div style={{ display: "flex", alignItems: "center", gap: "var(--space-2)" }}>
        <Tabs
          label="Studio"
          tabs={TABS.map((t) => ({ id: t, label: label(t) }))}
          active={tab}
          onActivate={(id) => setTab(id as Tab)}
        />
        <Button onClick={onOpenBoard}>Task board</Button>
      </div>
      <div role="tabpanel" aria-label={tab} style={{ flex: 1, minHeight: 0, overflow: "auto", padding: 4 }}>
        {tab === "Approvals" && <Approvals session={session} studio={studio} />}
        {tab === "Status" && <StudioStatus session={session} studio={studio} />}
        {tab === "Claude Code" && (
          <Launcher shell={tauriShell()} budgetUsd={studio.status?.budgets.headless_max_budget_usd ?? null} />
        )}
      </div>
    </section>
  );
}
