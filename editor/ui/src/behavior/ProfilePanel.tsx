// A behavior profile's tab (M23b 23b.3, ADR-0304 E10): how an actor behaves, as a form. The profile
// itself and each of its variants are layers; every setting shows the value it has and where that
// comes from, set here or not. A pure Engine API client: `ai.profile_read` and `ai.file_edit`.
import { useEffect, useState } from "react";

import type { EditorSession } from "../engine/session";
import { Button } from "../ui/Button";
import "../ui/styles";
import { mayBeBrain } from "./files";
import { type From, GROUPS, NAMED, namesIn, pointer, type ProfileReading, type Setting, valueOf } from "./profile";
import { useFileEdit } from "./useFileEdit";
import { useReading } from "./useReading";
import { type Kind, KEY_KINDS, number, text, truth, whole } from "./values";
import { ValueField } from "./ValueField";

const ORIGIN: Record<From, string> = { here: "set here", profile: "profile", default: "default" };

/** What every row needs to show and change one layer. */
interface Form {
  reading: ProfileReading;
  variant: string | undefined;
  set: (path: readonly string[], value: unknown) => void;
}

interface RowProps {
  form: Form;
  path: readonly string[];
  label: string;
  /** Told apart from the same setting elsewhere: `Up to of bite`. */
  name?: string;
  kind: Kind;
  unit?: string | undefined;
  fallback?: unknown;
  offers?: readonly string[] | undefined;
}

/** One setting: its value here, else the one that holds, and a way back to that. */
function Row({ form, path, label, name = label, kind, unit, fallback, offers }: RowProps) {
  const { value, from } = valueOf(form.reading, form.variant, path, fallback);
  // The brain is never unset in the profile itself.
  const back = from === "here" && !(path[0] === "brain" && form.variant === undefined);
  return (
    <div className="cn-form-row" data-from={from}>
      <span>{label}</span>
      <ValueField
        label={name}
        kind={kind}
        value={value}
        unit={unit}
        offers={offers}
        onCommit={(v) => form.set(path, v)}
      />
      {back ? (
        <Button
          aria-label={`Reset ${name}`}
          title="Take this out, so the default holds"
          onClick={() => form.set(path, null)}
        >
          Reset
        </Button>
      ) : (
        <i>{path[0] === "brain" ? "" : ORIGIN[from]}</i>
      )}
    </div>
  );
}

function Rows({
  form,
  at,
  settings,
  defaults,
  of,
}: {
  form: Form;
  at: string[];
  settings: Setting[];
  defaults: string;
  of?: string;
}) {
  return settings.map((s) => (
    <Row
      key={s.name}
      form={form}
      path={[...at, s.name]}
      label={s.label}
      name={of === undefined ? s.label : `${s.label} of ${of}`}
      kind={s.kind}
      unit={s.unit}
      fallback={form.reading.defaults[defaults]?.[s.name]}
    />
  ));
}

/** Adds something by name. */
function AddName({
  one,
  taken,
  offers,
  onAdd,
}: {
  one: string;
  taken: string[];
  offers?: string[];
  onAdd: (name: string) => void;
}) {
  const [name, setName] = useState("");
  const is = name.trim();
  const list = `add-${one.replaceAll(" ", "-")}`;
  return (
    <form
      className="cn-form-add"
      onSubmit={(e) => {
        e.preventDefault();
        if (is === "" || taken.includes(is)) return;
        onAdd(is);
        setName("");
      }}
    >
      <input
        className="cn-field"
        aria-label={`New ${one}`}
        placeholder={`new ${one}`}
        list={list}
        value={name}
        onChange={(e) => setName(e.target.value)}
      />
      <datalist id={list}>
        {offers
          ?.filter((o) => !taken.includes(o))
          .map((o) => (
            <option key={o} value={o} />
          ))}
      </datalist>
      <Button type="submit" disabled={is === "" || taken.includes(is)}>
        Add
      </Button>
    </form>
  );
}

const LOST: Record<string, string> = {
  GoToLastSeen: "goes to where it last saw them, then stops",
  Search: "goes there, then searches",
  Stop: "stops at once",
};

/** What it does when it loses sight of whom it follows. */
function LostSight({ form }: { form: Form }) {
  const { value, from } = valueOf(form.reading, form.variant, ["lost_sight"], form.reading.defaults["lost_sight"]);
  const search = (value as { Search?: { seconds: number; radius: number } }).Search;
  const set = (v: unknown) => form.set(["lost_sight"], v);
  return (
    <>
      <div className="cn-form-row" data-from={from}>
        <span>Loses sight</span>
        <select
          className="cn-field"
          aria-label="Loses sight"
          value={search === undefined ? String(value) : "Search"}
          onChange={(e) => set(e.target.value === "Search" ? { Search: { seconds: 6, radius: 6 } } : e.target.value)}
        >
          {Object.entries(LOST).map(([name, words]) => (
            <option key={name} value={name}>
              {words}
            </option>
          ))}
        </select>
        {from === "here" ? (
          <Button aria-label="Reset Loses sight" onClick={() => set(null)}>
            Reset
          </Button>
        ) : (
          <i>{ORIGIN[from]}</i>
        )}
      </div>
      {search !== undefined &&
        (["seconds", "radius"] as const).map((field) => (
          <div key={field} className="cn-form-row" data-from={from}>
            <span>{field === "seconds" ? "Searches for" : "Searches within"}</span>
            <ValueField
              label={field === "seconds" ? "Searches for" : "Searches within"}
              kind={number}
              unit={field === "seconds" ? "s" : "m"}
              value={search[field]}
              onCommit={(v) => set({ Search: { ...search, [field]: v } })}
            />
            <i />
          </div>
        ))}
    </>
  );
}

/** The turn an action needs with its target: a pool, and what it costs. */
function ActionTurn({ form, action }: { form: Form; action: string }) {
  const path = ["actions", action, "turn"];
  const { value, from } = valueOf(form.reading, form.variant, path);
  const turn = value as { pool: string; cost: number } | undefined;
  return (
    <>
      <div className="cn-form-row" data-from={from}>
        <span>Needs a turn from</span>
        <ValueField
          label={`Needs a turn from of ${action}`}
          kind={text}
          value={turn?.pool}
          onCommit={(pool) => form.set(path, { pool, cost: turn?.cost ?? 1 })}
        />
        {from === "here" ? (
          <Button aria-label={`Reset Needs a turn from of ${action}`} onClick={() => form.set(path, null)}>
            Reset
          </Button>
        ) : (
          <i>{ORIGIN[from]}</i>
        )}
      </div>
      {turn !== undefined && (
        <div className="cn-form-row" data-from={from}>
          <span>The turn costs</span>
          <ValueField
            label={`The turn costs of ${action}`}
            kind={whole}
            value={turn.cost}
            onCommit={(cost) => form.set(path, { ...turn, cost })}
          />
          <i />
        </div>
      )}
    </>
  );
}

/** A group of named things: interests, actions, turn pools. */
function Named({ form, group, offers }: { form: Form; group: (typeof NAMED)[number]; offers: string[] }) {
  const names = namesIn(form.reading, form.variant, [group.at]);
  return (
    <section aria-label={group.title}>
      <h3>{group.title}</h3>
      {names.map((name) => {
        const own = valueOf(form.reading, form.variant, [group.at, name]).from === "here";
        return (
          <fieldset key={name} className="cn-form-entry">
            <legend>
              {name}
              {own && (
                <Button aria-label={`Remove ${name}`} onClick={() => form.set([group.at, name], null)}>
                  Remove
                </Button>
              )}
            </legend>
            <Rows form={form} at={[group.at, name]} settings={group.settings} defaults={group.defaults} of={name} />
            {group.at === "actions" && <ActionTurn form={form} action={name} />}
          </fieldset>
        );
      })}
      <AddName one={group.one} taken={names} offers={offers} onAdd={(name) => form.set([group.at, name], {})} />
    </section>
  );
}

/** Values its brain starts with. */
function StartKeys({ form, keys }: { form: Form; keys: Record<string, string> }) {
  const own = namesIn(form.reading, form.variant, ["keys"]);
  const settable = Object.keys(keys).filter((k) => KEY_KINDS[keys[k] ?? ""] !== undefined);
  const names = [...new Set([...settable, ...own])].sort();
  if (names.length === 0) return null;
  return (
    <section aria-label="What it starts out knowing">
      <h3>What it starts out knowing</h3>
      {names.map((name) => {
        const path = ["keys", name];
        const { value } = valueOf(form.reading, form.variant, path);
        const held = value === undefined ? undefined : Object.entries(value as object)[0];
        const ty = keys[name] ?? held?.[0] ?? "Text";
        const kind = KEY_KINDS[ty] ?? text;
        // A key's value names its type: `{ Float: 1 }`.
        const typed: Kind = {
          ...kind,
          show: (v) => {
            const inner = typeof v === "object" && v !== null ? (Object.values(v)[0] as unknown) : v;
            return v === "None" ? "" : kind.show(inner);
          },
          read: (t) => {
            const read = kind.read(t);
            return "wrong" in read ? read : { value: { [ty]: read.value } };
          },
          ...(kind.choices === undefined
            ? {}
            : { choices: Object.fromEntries(Object.entries(kind.choices).map(([k, v]) => [k, { [ty]: v }])) }),
        };
        return <Row key={name} form={form} path={path} label={name} kind={typed} />;
      })}
    </section>
  );
}

/** The topics it answers. */
function Answers({ form }: { form: Form }) {
  const topics = namesIn(form.reading, form.variant, ["calls", "answers"]);
  return (
    <>
      {topics.map((topic) => (
        <Row key={topic} form={form} path={["calls", "answers", topic]} label={`Answers “${topic}”`} kind={truth} />
      ))}
      <AddName one="topic it answers" taken={topics} onAdd={(topic) => form.set(["calls", "answers", topic], true)} />
    </>
  );
}

function useBrains(session: EditorSession): string[] {
  const [brains, setBrains] = useState<string[]>([]);
  useEffect(() => {
    let stopped = false;
    session.call<{ files: { path: string }[] }>("project.files").then(
      ({ files }) => !stopped && setBrains(files.map((f) => f.path).filter(mayBeBrain)),
      () => undefined,
    );
    return () => {
      stopped = true;
    };
  }, [session]);
  return brains;
}

interface Props {
  session: EditorSession;
  /** The `.profile.ron` file. */
  path: string;
  onOpenBrain: (path: string) => void;
  onAgentEdit?: () => void;
}

export function ProfilePanel({ session, path, onOpenBrain, onAgentEdit }: Props) {
  const { reading, error } = useReading<ProfileReading>(session, "ai.profile_read", path, onAgentEdit);
  const { edit, refused, dismiss } = useFileEdit(session, path);
  const brains = useBrains(session);
  const [layer, setLayer] = useState<string>();
  if (reading === undefined)
    return (
      <p className={error === undefined ? "cn-mat-loading" : "cn-mat-loading cn-graph-error"}>{error ?? "Opening…"}</p>
    );
  const variants = Object.keys(reading.profile.variants);
  // A variant someone else removed leaves the profile itself showing.
  const variant = layer !== undefined && variants.includes(layer) ? layer : undefined;
  const form: Form = {
    reading,
    variant,
    set: (at, value) => edit({ at: pointer(variant, at), value }),
  };
  const brain = String(valueOf(reading, variant, ["brain"], reading.profile.brain).value);
  const offer = reading.brains[brain];
  const interests = Object.entries(offer?.keys ?? {}).flatMap(([key, ty]) => (ty === "Entity" ? [key] : []));
  const offers: Record<string, string[]> = { actions: offer?.actions ?? [], interests };
  const group = (at: string) => GROUPS.filter((g) => g.at === at);
  return (
    <div className="cn-graph" role="group" aria-label={`Profile: ${path}`}>
      <div className="cn-graph-bar">
        <span className="cn-graph-path">{path}</span>
        <span style={{ flex: 1 }} />
        <Button variant="primary" onClick={() => onOpenBrain(brain)}>
          Open its brain
        </Button>
      </div>
      {refused !== undefined && (
        <p className="cn-brain-banner cn-graph-error" role="alert">
          Not changed. {refused} <Button onClick={dismiss}>OK</Button>
        </p>
      )}
      {[
        ...(error === undefined ? [] : [error]),
        ...reading.problems.map((p) => `${p.at.replace(/^settings\./, "")}: ${p.problem}`),
      ].map((p) => (
        <p key={p} className="cn-brain-banner cn-graph-error" role="note">
          {p}
        </p>
      ))}
      <div className="cn-form-layers" role="tablist" aria-label="Variants">
        {[undefined, ...variants].map((v) => (
          <button
            key={v ?? ""}
            type="button"
            role="tab"
            className="cn-form-layer"
            aria-selected={v === variant}
            onClick={() => setLayer(v)}
          >
            {v ?? "Profile"}
          </button>
        ))}
        <AddName
          one="variant"
          taken={variants}
          onAdd={(name) => {
            edit({ at: pointer(name, []), value: {} });
            setLayer(name);
          }}
        />
        {variant !== undefined && (
          <Button variant="danger" onClick={() => edit({ at: pointer(variant, []), value: null })}>
            Remove this variant
          </Button>
        )}
      </div>
      <div className="cn-form" key={variant ?? ""}>
        <p className="cn-brain-kind cn-form-lead">
          {variant === undefined
            ? "How an actor with this profile behaves. What isn't set here uses the default shown."
            : `What “${variant}” changes while a script has it on. Everything else stays as the profile has it.`}
        </p>
        <div className="cn-form-columns">
          <section aria-label="Who it is">
            <h3>Who it is</h3>
            <Row
              form={form}
              path={["brain"]}
              label="Brain"
              kind={text}
              fallback={reading.profile.brain}
              offers={brains}
            />
            <Row form={form} path={["side"]} label="Side" kind={text} />
          </section>
          {["moves", "senses"].flatMap(group).map((g) => (
            <section key={g.at} aria-label={g.title}>
              <h3>{g.title}</h3>
              <Rows form={form} at={[g.at]} settings={g.settings} defaults={g.at} />
            </section>
          ))}
          {NAMED.map((g) => (
            <Named key={g.at} form={form} group={g} offers={offers[g.at] ?? []} />
          ))}
          {group("give_up").map((g) => (
            <section key={g.at} aria-label={g.title}>
              <h3>{g.title}</h3>
              <LostSight form={form} />
              <Rows form={form} at={[g.at]} settings={g.settings} defaults={g.at} />
            </section>
          ))}
          {group("calls").map((g) => (
            <section key={g.at} aria-label={g.title}>
              <h3>{g.title}</h3>
              <Rows form={form} at={[g.at]} settings={g.settings} defaults={g.at} />
              <Answers form={form} />
            </section>
          ))}
          <StartKeys form={form} keys={offer?.keys ?? {}} />
        </div>
      </div>
    </div>
  );
}
