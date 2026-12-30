// A position query's tab (M23b 23b.3): how a brain finds a place to stand, as a form, beside a
// “try it” for an actor in play. A pure Engine API client: `ai.query_read` and `ai.file_edit`.
import type { EditorSession } from "../engine/session";
import { Button } from "../ui/Button";
import "../ui/styles";
import {
  become,
  FIELDS,
  FILTERS,
  GENERATORS,
  holds,
  inOrder,
  MEASURES,
  nameOf,
  NEW_SCORE,
  type Part,
  type PositionQuery,
  type Subject,
  SUBJECTS,
  type Variant,
} from "./query";
import { type Curve, ScoreCurve } from "./ScoreCurve";
import { TryQuery } from "./TryQuery";
import { useFileEdit } from "./useFileEdit";
import { useReading } from "./useReading";
import { span, text, truth } from "./values";
import { ValueField } from "./ValueField";

type Set = (at: string, value: unknown) => void;

function Line({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="cn-form-row">
      <span>{label}</span>
      {children}
    </div>
  );
}

/** Whom a part is about: the actor itself, or something its brain remembers. */
function SubjectLine({
  label,
  name,
  value,
  at,
  set,
}: {
  label: string;
  name: string;
  value: Subject;
  at: string;
  set: Set;
}) {
  const key = typeof value === "string" ? undefined : value.Key;
  return (
    <Line label={label}>
      <span className="cn-form-value">
        <select
          className="cn-field"
          aria-label={name}
          value={key === undefined ? "Me" : "Key"}
          onChange={(e) => set(at, e.target.value === "Me" ? "Me" : { Key: "threat" })}
        >
          <option value="Me">the actor itself</option>
          <option value="Key">what it remembers as</option>
        </select>
        {key !== undefined && (
          <ValueField label={`${name}: key`} kind={text} value={key} onCommit={(k) => set(at, { Key: k })} />
        )}
      </span>
    </Line>
  );
}

function PartLines({
  label,
  parts,
  value,
  at,
  set,
  of,
}: {
  label: string;
  parts: Record<string, Part>;
  value: Variant;
  at: string;
  set: Set;
  of: string;
}) {
  const kind = nameOf(value);
  const held = holds(value);
  const subject = held === "Me" || (typeof held === "object" && held !== null && "Key" in held);
  const fields = subject || typeof held !== "object" || held === null ? [] : inOrder(held);
  return (
    <>
      <Line label={label}>
        <select
          className="cn-field"
          aria-label={`${label} of ${of}`}
          value={kind}
          onChange={(e) => set(at, become(parts, e.target.value, value))}
        >
          {Object.entries(parts).map(([name, { words }]) => (
            <option key={name} value={name}>
              {words}
            </option>
          ))}
        </select>
      </Line>
      {subject && (
        <SubjectLine label="Whom" name={`Whom of ${of}`} value={held as Subject} at={`${at}/${kind}`} set={set} />
      )}
      {fields.map(([name, v]) => {
        const here = `${at}/${kind}/${name}`;
        const about = SUBJECTS[name];
        if (about !== undefined)
          return (
            <SubjectLine key={name} label={about} name={`${about} of ${of}`} value={v as Subject} at={here} set={set} />
          );
        if (name === "measure")
          return (
            <PartLines key={name} label="Measure" parts={MEASURES} value={v as Variant} at={here} set={set} of={of} />
          );
        const field = FIELDS[name];
        return field === undefined ? null : (
          <Line key={name} label={field.label}>
            <ValueField
              label={`${field.label} of ${of}`}
              kind={field.kind}
              unit={field.unit}
              value={v}
              onCommit={(next) => set(here, next)}
            />
            {(name === "min" || name === "max") && v !== null && (
              <Button aria-label={`No ${field.label.toLowerCase()} of ${of}`} onClick={() => set(here, null)}>
                No limit
              </Button>
            )}
          </Line>
        );
      })}
    </>
  );
}

interface Props {
  session: EditorSession;
  /** The `.query.ron` file. */
  path: string;
  onAgentEdit?: () => void;
}

export function QueryPanel({ session, path, onAgentEdit }: Props) {
  const { reading, error } = useReading<{ query: PositionQuery; problem: string | null }>(
    session,
    "ai.query_read",
    path,
    onAgentEdit,
  );
  const { edit, refused, dismiss } = useFileEdit(session, path);
  if (reading === undefined)
    return (
      <p className={error === undefined ? "cn-mat-loading" : "cn-mat-loading cn-graph-error"}>{error ?? "Opening…"}</p>
    );
  const { query, problem } = reading;
  const set: Set = (at, value) => edit({ at, value });
  return (
    <div className="cn-graph" role="group" aria-label={`Position query: ${path}`}>
      <div className="cn-graph-bar">
        <span className="cn-graph-path">{path}</span>
      </div>
      {refused !== undefined && (
        <p className="cn-brain-banner cn-graph-error" role="alert">
          Not changed. {refused} <Button onClick={dismiss}>OK</Button>
        </p>
      )}
      {[error, problem].map(
        (p) =>
          typeof p === "string" && (
            <p key={p} className="cn-brain-banner cn-graph-error" role="note">
              {p}
            </p>
          ),
      )}
      <div className="cn-form-split">
        <div className="cn-form">
          <div className="cn-form-columns">
            <section aria-label="Points to look at">
              <h3>Points to look at</h3>
              <PartLines
                label="On"
                parts={GENERATORS}
                value={query.generator}
                at="/generator"
                set={set}
                of="the points"
              />
              <Line label="Move onto walkable ground">
                <ValueField
                  label="Move onto walkable ground"
                  kind={truth}
                  value={query.on_navmesh}
                  onCommit={(v) => set("/on_navmesh", v)}
                />
              </Line>
            </section>
            <section aria-label="Keep only points">
              <h3>Keep only points</h3>
              {query.filters.map((filter, i) => (
                <fieldset key={i} className="cn-form-entry">
                  <legend>
                    Rule {i + 1}
                    <Button aria-label={`Remove rule ${i + 1}`} onClick={() => set(`/filters/${i}`, null)}>
                      Remove
                    </Button>
                  </legend>
                  <PartLines
                    label="That are"
                    parts={FILTERS}
                    value={filter}
                    at={`/filters/${i}`}
                    set={set}
                    of={`rule ${i + 1}`}
                  />
                </fieldset>
              ))}
              <Button onClick={() => set("/filters/-", "Reachable")}>Add a rule</Button>
            </section>
            <section aria-label="Score the rest by">
              <h3>Score the rest by</h3>
              {query.scores.map((score, i) => (
                <fieldset key={i} className="cn-form-entry">
                  <legend>
                    Score {i + 1}
                    <Button aria-label={`Remove score ${i + 1}`} onClick={() => set(`/scores/${i}`, null)}>
                      Remove
                    </Button>
                  </legend>
                  <PartLines
                    label="Measure"
                    parts={MEASURES}
                    value={score.measure}
                    at={`/scores/${i}/measure`}
                    set={set}
                    of={`score ${i + 1}`}
                  />
                  <Line label="Left to right">
                    <ValueField
                      label={`Left to right of score ${i + 1}`}
                      kind={span}
                      value={score.range}
                      onCommit={(v) => set(`/scores/${i}/range`, v)}
                    />
                  </Line>
                  <ScoreCurve
                    session={session}
                    label={`score ${i + 1}`}
                    source={{ curve: score.curve }}
                    onChange={(curve: Curve) => set(`/scores/${i}/curve`, curve)}
                  />
                </fieldset>
              ))}
              <Button onClick={() => set("/scores/-", NEW_SCORE)}>Add a score</Button>
            </section>
          </div>
        </div>
        <aside className="cn-brain-details" aria-label="Try the query">
          <TryQuery session={session} path={path} />
        </aside>
      </div>
    </div>
  );
}
