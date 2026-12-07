// The code tab's look (ADR-0380 Nightfall): the editor's grounds and type, and syntax colours
// taken from the kind palette (never the crew or signal colours, which mean people and state).
import { HighlightStyle, syntaxHighlighting } from "@codemirror/language";
import { EditorView } from "@codemirror/view";
import { tags as t } from "@lezer/highlight";

import { colour, font, kind } from "../theme/tokens";

/** Syntax colours by role. */
export const syntax = {
  keyword: kind.graph,
  string: kind.image,
  number: kind.prefab,
  comment: colour.mute,
  type: kind.scene,
  function: kind.model,
  property: kind.lut,
  macro: kind.folder,
  punctuation: colour.haze,
} as const;

const highlight = HighlightStyle.define([
  { tag: [t.keyword, t.controlKeyword, t.moduleKeyword, t.definitionKeyword, t.modifier], color: syntax.keyword },
  { tag: [t.string, t.special(t.string), t.regexp, t.character], color: syntax.string },
  { tag: [t.number, t.bool, t.null, t.atom], color: syntax.number },
  { tag: [t.comment, t.lineComment, t.blockComment, t.docComment], color: syntax.comment, fontStyle: "italic" },
  { tag: [t.typeName, t.className, t.namespace], color: syntax.type },
  { tag: [t.function(t.variableName), t.function(t.propertyName)], color: syntax.function },
  { tag: [t.propertyName, t.attributeName, t.labelName], color: syntax.property },
  { tag: [t.macroName, t.meta, t.processingInstruction], color: syntax.macro },
  { tag: [t.operator, t.punctuation, t.bracket, t.separator], color: syntax.punctuation },
  { tag: t.heading, color: syntax.keyword, fontWeight: "bold" },
  { tag: t.emphasis, fontStyle: "italic" },
  { tag: t.strong, fontWeight: "bold" },
  { tag: t.link, color: syntax.function, textDecoration: "underline" },
  { tag: t.invalid, color: colour.plasma },
]);

const look = EditorView.theme(
  {
    "&": { height: "100%", background: colour.hull, color: colour.starlight, fontSize: "13px" },
    ".cm-scroller": { fontFamily: font.mono, lineHeight: "1.55" },
    ".cm-content": { caretColor: colour.ion },
    ".cm-cursor, .cm-dropCursor": { borderLeftColor: colour.ion },
    "&.cm-focused .cm-selectionBackground, .cm-selectionBackground, ::selection": {
      background: `${colour.ion}33 !important`,
    },
    ".cm-gutters": { background: colour.hull, color: colour.faint, border: "none" },
    ".cm-activeLineGutter": { background: colour.deck, color: colour.haze },
    ".cm-activeLine": { background: `${colour.deck}99` },
    ".cm-matchingBracket": { background: `${colour.ion}26`, outline: `1px solid ${colour.ion}66` },
    ".cm-searchMatch": { background: `${colour.amber}40` },
    ".cm-panels": { background: colour.deck, color: colour.starlight, borderColor: colour.rim },
    ".cm-panels input, .cm-panels button": { font: `12px ${font.ui}` },
    ".cm-foldPlaceholder": { background: colour.deck, border: `1px solid ${colour.rim}`, color: colour.haze },
    ".cm-tooltip": { background: colour.deck, border: `1px solid ${colour.rim}` },
  },
  { dark: true },
);

/** The code tab's theme and highlighting. */
export const codeTheme = [look, syntaxHighlighting(highlight)];
