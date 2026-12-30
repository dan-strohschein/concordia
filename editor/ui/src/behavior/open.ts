// Which tab a graph file opens in (M23b 23b.1): a brain in the Behavior tab, any other graph in the
// Graph panel. Only the engine knows a `.graph.ron`'s kind.
import type { EditorSession } from "../engine/session";
import type { WorkspaceTab } from "../workspace/tabs";
import { isProfile, isQuery, isTree } from "./files";

/** The tab for the graph or behavior file at `path`; an unreadable file opens as a graph, which says why. */
export async function graphTab(session: EditorSession, path: string): Promise<WorkspaceTab> {
  if (isProfile(path)) return { kind: "profile", path };
  if (isQuery(path)) return { kind: "query", path };
  if (isTree(path)) return { kind: "behavior", path };
  const kind = await session.call<{ graph: { kind?: string } }>("graph.read", { path }).then(
    (r) => r.graph.kind,
    () => undefined,
  );
  return { kind: kind === "Behavior" ? "behavior" : "graph", path };
}
