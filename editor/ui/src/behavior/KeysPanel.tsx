// What a brain remembers (M23b 23b.3): add, change the type of, rename and forget its keys. A rename
// is the engine's (`ai.key_rename`): it changes every file that uses the key, and says which first.
import { useState } from "react";

import { EDITOR_ACTOR, type EditorSession } from "../engine/session";
import { useLatest } from "../engine/useLatest";
import type { GraphEdit } from "../graph/model";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import type { BrainGraph } from "./brain";
import { plain } from "./words";

/** The types a key may have, in plain words. */
export const TYPES: Record<string, string> = {
  bool: "yes or no",
  i32: "whole number",
  f32: "number",
  String: "text",
  Vec3: "place",
  EntityId: "someone or something",
};

interface Renamed {
  renamed: [string, string][];
  files: string[];
  mentions: { path: string; line: number; text: string }[];
}

/** Asks for a key's new name, showing what will change as it is typed. */
function RenameKey({
  session,
  path,
  from,
  onClose,
}: {
  session: EditorSession;
  path: string;
  from: string;
  onClose: () => void;
}) {
  const [to, setTo] = useState(from);
  const [refused, setRefused] = useState<string>();
  const ask = to.trim() === from ? undefined : { path, from, to: to.trim(), preview: true };
  const { answer, current } = useLatest<Renamed>(session, "ai.key_rename", ask);
  const would = current ? answer?.result : undefined;
  const rename = () => {
    if (would === undefined) return;
    session
      .call("ai.key_rename", { path, from, to: to.trim(), actor: EDITOR_ACTOR })
      .then(onClose, (e: unknown) => setRefused(e instanceof Error ? e.message : String(e)));
  };
  const why = refused ?? (current ? answer?.error : undefined);
  return (
    <Dialog
      label={`Rename ${from}`}
      onCancel={onClose}
      onSubmit={rename}
      actions={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" disabled={would === undefined}>
            Rename
          </Button>
        </>
      }
    >
      <div className="cn-brain-asking">
        <label className="cn-brain-field">
          <span>New name</span>
          <input
            className="cn-field"
            autoFocus
            value={to}
            onChange={(e) => {
              setTo(e.target.value);
              setRefused(undefined);
            }}
          />
        </label>
        {why !== undefined && (
          <p role="alert" className="cn-graph-error">
            {why}
          </p>
        )}
        {would !== undefined && (
          <>
            {would.renamed.length > 1 && (
              <p>Together: {would.renamed.map(([a, b]) => `${a} becomes ${b}`).join(", ")}.</p>
            )}
            <p>Changes, as one undo step:</p>
            <ul aria-label="Files that change">
              {would.files.map((f) => (
                <li key={f}>{f}</li>
              ))}
            </ul>
            {would.mentions.length > 0 && (
              <>
                <p>Not changed. These name it too, so check them yourself:</p>
                <ul aria-label="To check by hand">
                  {would.mentions.map((m) => (
                    <li key={`${m.path}:${m.line}`}>
                      {m.path}:{m.line} <code>{m.text}</code>
                    </li>
                  ))}
                </ul>
              </>
            )}
          </>
        )}
      </div>
    </Dialog>
  );
}

interface Props {
  session: EditorSession;
  path: string;
  graph: BrainGraph;
  /** Absent for a brain that opens only to look at (its keys can still be renamed). */
  onEdit?: ((edits: GraphEdit[]) => void) | undefined;
}

export function KeysPanel({ session, path, graph, onEdit }: Props) {
  const [renaming, setRenaming] = useState<string>();
  const [name, setName] = useState("");
  const [ty, setTy] = useState("f32");
  const keys = graph.variables ?? [];
  const clash = keys.some((k) => k.name === name.trim());
  const types = Object.entries(TYPES).map(([value, words]) => (
    <option key={value} value={value}>
      {words}
    </option>
  ));
  return (
    <>
      <h3>What it remembers</h3>
      {keys.length === 0 && <p className="cn-brain-kind">Nothing yet.</p>}
      <ul className="cn-keys" aria-label="Keys">
        {keys.map((k) => (
          <li key={k.name}>
            <button type="button" className="cn-keys-name" title="Rename" onClick={() => setRenaming(k.name)}>
              {plain(k.name)}
            </button>
            {onEdit === undefined ? (
              <span>{TYPES[k.ty] ?? k.ty}</span>
            ) : (
              <>
                <select
                  className="cn-field"
                  aria-label={`Type of ${k.name}`}
                  value={k.ty}
                  onChange={(e) => onEdit([{ SetVariable: { name: k.name, ty: e.target.value, default: null } }])}
                >
                  {types}
                </select>
                <Button aria-label={`Forget ${k.name}`} onClick={() => onEdit([{ RemoveVariable: { name: k.name } }])}>
                  ×
                </Button>
              </>
            )}
          </li>
        ))}
      </ul>
      {onEdit !== undefined && (
        <form
          className="cn-keys-new"
          onSubmit={(e) => {
            e.preventDefault();
            if (name.trim() === "" || clash) return;
            onEdit([{ SetVariable: { name: name.trim(), ty, default: null } }]);
            setName("");
          }}
        >
          <input
            className="cn-field"
            aria-label="New key"
            placeholder="new_key"
            value={name}
            aria-invalid={clash}
            onChange={(e) => setName(e.target.value)}
          />
          <select
            className="cn-field"
            aria-label="Type of the new key"
            value={ty}
            onChange={(e) => setTy(e.target.value)}
          >
            {types}
          </select>
          <Button type="submit" disabled={name.trim() === "" || clash}>
            Add
          </Button>
        </form>
      )}
      {renaming !== undefined && (
        <RenameKey session={session} path={path} from={renaming} onClose={() => setRenaming(undefined)} />
      )}
    </>
  );
}
