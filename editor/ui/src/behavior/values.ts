// Settings as text and back (M23b 23b.3): how each kind of value in a profile or a position query
// reads in its box, and what may be typed there. Whether a value makes sense is the engine's to say.

export type Read = { value: unknown } | { wrong: string };

/** How a kind of value is written in a box. */
export interface Kind {
  show: (value: unknown) => string;
  read: (text: string) => Read;
  /** The only values, by what is shown (a list instead of a box). */
  choices?: Record<string, unknown>;
  /** What to type, shown when the text can't be read. */
  hint: string;
}

const round = (n: unknown) => String(Number(Number(n).toFixed(4)));
const numbers = (text: string): number[] | undefined => {
  const parts = text.split(/[\s,]+|\bto\b|–/).filter((p) => p !== "");
  const read = parts.map(Number);
  return read.length > 0 && read.every(Number.isFinite) ? read : undefined;
};
const names = (text: string) =>
  text
    .split(",")
    .map((n) => n.trim())
    .filter((n) => n !== "");
const kind = (hint: string, show: Kind["show"], read: (text: string) => unknown): Kind => ({
  hint,
  show,
  read: (text) => {
    const value = read(text.trim());
    return value === undefined ? { wrong: hint } : { value };
  },
});
const choice = (choices: Record<string, unknown>): Kind => ({
  hint: "Pick one from the list.",
  choices,
  show: (value) => {
    const is = JSON.stringify(value);
    return Object.keys(choices).find((k) => JSON.stringify(choices[k]) === is) ?? String(value);
  },
  read: (text) => (text in choices ? { value: choices[text] } : { wrong: "Pick one from the list." }),
});

export const number = kind("Type a number.", round, (t) => {
  const read = numbers(t);
  return read?.length === 1 ? read[0] : undefined;
});
export const whole = kind("Type a whole number.", String, (t) => (/^-?\d+$/.test(t) ? Number(t) : undefined));
export const text = kind("Type a name.", String, (t) => (t === "" ? undefined : t));
export const truth = choice({ yes: true, no: false });
export const span = kind(
  "Type two numbers: 0.2 to 1.",
  (v) => (v as number[]).map(round).join(" to "),
  (t) => {
    const read = numbers(t);
    return read?.length === 2 ? read : undefined;
  },
);
export const place = kind(
  "Type three numbers: x, y, z.",
  (v) => (v as number[]).map(round).join(", "),
  (t) => {
    const read = numbers(t);
    return read?.length === 3 ? read : undefined;
  },
);
export const list = kind("Type numbers: 4, 8.", (v) => (v as number[]).map(round).join(", "), numbers);
/** Whom an actor takes for hostile. */
export const sides = kind(
  "",
  (v) => ((v as string[]).length === 0 ? "every other side" : (v as string[]).join(", ")),
  (t) => (t === "every other side" ? [] : names(t)),
);
/** Whom an interest notices (`ai.Notice`). */
export const notice = kind(
  "",
  (v) => (v === "OtherSides" ? "every other side" : (v as { Sides: string[] }).Sides.join(", ")),
  (t) => (t === "" || t === "every other side" ? "OtherSides" : { Sides: names(t) }),
);
/** A limit that may be off (`ai.Limit`). */
export const limit = kind(
  "Type a number, or “never”.",
  (v) => (v === "Never" ? "never" : round((v as { At: number }).At)),
  (t) => {
    if (t === "" || t.toLowerCase() === "never") return "Never";
    const read = numbers(t);
    return read?.length === 1 ? { At: read[0] } : undefined;
  },
);
export const pick = choice({ "the strongest memory": "Strongest", "the nearest": "Nearest" });
export const order = choice({ "whoever waited longest": "Fair", "the nearest": "Nearest" });

/** The kinds a blackboard value may have in a file (`ai.BbValue`), by the key's type. */
export const KEY_KINDS: Record<string, Kind> = { Bool: truth, Int: whole, Float: number, Vec3: place, Text: text };
