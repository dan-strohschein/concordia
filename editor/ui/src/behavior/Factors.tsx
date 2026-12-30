// What an option of “Pick what scores best” is scored by (M23b 23b.3): each factor's source and its
// curve.
import type { EditorSession } from "../engine/session";
import type { GraphEdit, Library } from "../graph/model";
import { Button } from "../ui/Button";
import type { BrainGraph } from "./brain";
import {
  addFactor,
  constants,
  factorsOf,
  removeFactor,
  setCurve,
  setSource,
  type Source,
  sourceOf,
  SOURCES,
} from "./factorEdits";
import { PinField } from "./PinField";
import { ScoreCurve } from "./ScoreCurve";
import { plain } from "./words";

interface Props {
  session: EditorSession;
  graph: BrainGraph;
  option: string;
  /** Absent: only to look at. */
  library?: Library | undefined;
  onEdit?: ((edits: GraphEdit[]) => void) | undefined;
}

export function Factors({ session, graph, option, library, onEdit }: Props) {
  const factors = factorsOf(graph, option);
  const scorable = (graph.variables ?? []).filter((v) => ["bool", "i32", "f32"].includes(v.ty)).map((v) => v.name);
  return (
    <>
      {factors.map((f, i) => {
        const source = sourceOf(f);
        const input = source === undefined ? undefined : f.inputs[source];
        const said = input !== undefined && "Value" in input ? String(Object.values(input.Value)[0]) : "?";
        const name = source === "key" ? plain(said) : said;
        const pin = library?.[f.op]?.inputs.find((p) => p.name === source);
        return (
          <fieldset key={f.pin} className="cn-form-entry">
            <legend>
              Scored by {name}
              {onEdit !== undefined && (
                <Button aria-label={`Remove factor ${i + 1}`} onClick={() => onEdit(removeFactor(f))}>
                  Remove
                </Button>
              )}
            </legend>
            {onEdit !== undefined && (
              <>
                <label className="cn-brain-field">
                  <span>From</span>
                  <select
                    className="cn-field"
                    value={source ?? ""}
                    onChange={(e) => {
                      const to = e.target.value as Source;
                      onEdit(setSource(f, to, to === "key" ? (scorable[0] ?? "") : "ai/score.graph.ron"));
                    }}
                  >
                    {source === undefined && <option value="">nothing</option>}
                    {Object.entries(SOURCES).map(([s, words]) => (
                      <option key={s} value={s}>
                        {words}
                      </option>
                    ))}
                  </select>
                </label>
                {pin !== undefined && (
                  <PinField
                    node={f.node}
                    pin={{ ...pin, required: true }}
                    input={input}
                    keys={scorable}
                    onEdit={onEdit}
                  />
                )}
              </>
            )}
            <ScoreCurve
              session={session}
              label={`factor ${i + 1}`}
              source={{ node: { op: f.op, inputs: constants(f) } }}
              onChange={onEdit === undefined ? undefined : (curve) => onEdit(setCurve(graph, option, f, curve))}
            />
          </fieldset>
        );
      })}
      {onEdit !== undefined && (
        <Button onClick={() => onEdit(addFactor(graph, option, scorable[0]))}>Add a factor</Button>
      )}
    </>
  );
}
