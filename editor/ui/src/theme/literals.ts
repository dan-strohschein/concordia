// Finds colour literals in source text, so colour comes only from the theme (ADR-0380).

/** A colour literal and the 1-based line it is on. */
export interface ColourLiteral {
  line: number;
  text: string;
}

// `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa` standing alone (not an id like `#dead-beef` or an
// entity like `&#123;`), or an `rgb()`/`rgba()`/`hsl()`/`hsla()` call (unless it is built from data:
// `rgb(${…})`).
const LITERAL =
  /(?<![\w&])#(?:[0-9a-fA-F]{8}|[0-9a-fA-F]{6}|[0-9a-fA-F]{3,4})(?![\w-])|\b(?:rgba?|hsla?)\((?!\$\{)[^)]*\)/g;

/** Every colour literal in `source`, in order. */
export function colourLiterals(source: string): ColourLiteral[] {
  return [...source.matchAll(LITERAL)].map((m) => ({
    line: source.slice(0, m.index).split("\n").length,
    text: m[0],
  }));
}
