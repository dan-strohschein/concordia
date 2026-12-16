// The Asset Browser (M20 20.5): the project's animations (`anim.clips`) for the preview model, with
// search. A click previews a clip in the viewport (click again to stop); a double-click opens it.
import { useEffect, useMemo, useState } from "react";

import type { MethodAnimClipsResult } from "../api/generated/MethodAnimClipsResult";
import type { EditorSession } from "../engine/session";
import { Icon } from "../icons/Icon";
import "../ui/styles";

export type ClipRow = MethodAnimClipsResult["clips"][number];

/** The drag type a clip row carries (its asset ref): a graph makes a Sequence Player of it. */
export const CLIP_DRAG = "application/x-concordia-clip";

interface Props {
  session: EditorSession;
  /** The model clips are matched against (its skeleton). */
  mesh?: string | undefined;
  /** The clip the tab edits (marked). */
  current: string;
  /** The clip previewed instead of the current one, if any. */
  previewing?: string | undefined;
  onPreview: (clip: string | undefined) => void;
  onOpen: (clip: string) => void;
  /** Bumped to re-list (an edit or import). */
  revision?: number;
}

/** Clips that fit `mesh`: every bone found (unknown when listed without a mesh). */
export const fits = (row: ClipRow): boolean => row.problem == null && (row.unmatched ?? []).length === 0;

export function AssetBrowser({ session, mesh, current, previewing, onPreview, onOpen, revision = 0 }: Props) {
  const [rows, setRows] = useState<ClipRow[]>([]);
  const [search, setSearch] = useState("");
  const [all, setAll] = useState(false);
  const [error, setError] = useState<string>();
  useEffect(() => {
    session.call<MethodAnimClipsResult>("anim.clips", mesh === undefined ? {} : { mesh }).then(
      (r) => {
        setRows(r.clips);
        setError(undefined);
      },
      (e: unknown) => setError(e instanceof Error ? e.message : String(e)),
    );
  }, [session, mesh, revision]);
  const shown = useMemo(() => {
    const needle = search.trim().toLowerCase();
    return rows.filter((r) => (all || fits(r)) && (needle === "" || r.name.toLowerCase().includes(needle)));
  }, [rows, search, all]);
  return (
    <div className="cn-browser">
      <div className="cn-skel-bar">
        <input
          type="search"
          aria-label="Search Assets"
          placeholder="Search Assets"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
        />
        <label className="cn-browser-all" title="List clips whose bones the preview model lacks too">
          <input type="checkbox" checked={all} onChange={(e) => setAll(e.target.checked)} /> All
        </label>
      </div>
      {error !== undefined && <p className="cn-anim-empty">{error}</p>}
      <ul role="listbox" aria-label="Animations" className="cn-browser-list">
        {shown.map((r) => (
          <li
            key={r.clip}
            role="option"
            aria-selected={r.clip === previewing}
            aria-current={r.clip === current ? "true" : undefined}
            title={`${r.clip}\n${r.frames} frames at ${r.rate} fps${r.problem ? `\n${r.problem}` : ""}`}
            className="cn-row"
            data-selected={r.clip === previewing}
            onClick={() => onPreview(r.clip === previewing ? undefined : r.clip)}
            onDoubleClick={() => onOpen(r.clip)}
            draggable
            onDragStart={(e) => {
              e.dataTransfer.setData(CLIP_DRAG, r.clip);
              e.dataTransfer.effectAllowed = "copy";
            }}
          >
            <Icon name="anim" size={12} />
            <span className="cn-row-label">{r.name}</span>
            <span className="cn-browser-kind">{r.kind === "text" ? "Editable" : "Imported"}</span>
          </li>
        ))}
        {shown.length === 0 && error === undefined && <p className="cn-anim-empty">No animations.</p>}
      </ul>
    </div>
  );
}
