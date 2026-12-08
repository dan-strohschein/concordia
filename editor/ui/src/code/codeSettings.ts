// Code tab settings (ADR-0384): per user, in local storage like the viewport's (ADR-0383).
import { indentUnit } from "@codemirror/language";
import { EditorState, type Extension } from "@codemirror/state";
import { EditorView, highlightWhitespace } from "@codemirror/view";
import { useCallback, useState } from "react";

import { browserStore, type KeyValueStore } from "../files/recent";

/** How code tabs show and indent text. */
export interface CodeSettings {
  /** Text size in px. */
  fontSize: number;
  /** Columns per indent step. */
  tabSize: number;
  /** Indent with spaces (else with tab characters). */
  insertSpaces: boolean;
  /** Wrap long lines instead of scrolling sideways. */
  wordWrap: boolean;
  /** Draw spaces and tabs as faint marks. */
  showWhitespace: boolean;
}

export const DEFAULT_CODE: CodeSettings = {
  fontSize: 13,
  tabSize: 4,
  insertSpaces: true,
  wordWrap: false,
  showWhitespace: false,
};

/** The smallest and largest text size. */
export const FONT_SIZE = { min: 10, max: 24 } as const;
/** The indent widths offered. */
export const TAB_SIZES = [2, 4, 8] as const;

const KEY = "concordia.code";

const fontOk = (v: unknown): v is number =>
  typeof v === "number" && Number.isInteger(v) && v >= FONT_SIZE.min && v <= FONT_SIZE.max;
const tabOk = (v: unknown): v is number => TAB_SIZES.some((t) => t === v);
const bool = (v: unknown, fallback: boolean) => (typeof v === "boolean" ? v : fallback);

/** The stored settings; anything missing, malformed or out of range is the default. */
export function loadCode(store: KeyValueStore | undefined): CodeSettings {
  let raw: unknown;
  try {
    raw = JSON.parse(store?.getItem(KEY) ?? "null");
  } catch {
    return DEFAULT_CODE;
  }
  if (typeof raw !== "object" || raw === null) return DEFAULT_CODE;
  const r = raw as Record<string, unknown>;
  return {
    fontSize: fontOk(r["fontSize"]) ? r["fontSize"] : DEFAULT_CODE.fontSize,
    tabSize: tabOk(r["tabSize"]) ? r["tabSize"] : DEFAULT_CODE.tabSize,
    insertSpaces: bool(r["insertSpaces"], DEFAULT_CODE.insertSpaces),
    wordWrap: bool(r["wordWrap"], DEFAULT_CODE.wordWrap),
    showWhitespace: bool(r["showWhitespace"], DEFAULT_CODE.showWhitespace),
  };
}

/** Stores `settings`; a text size or tab size out of range is refused. */
export function saveCode(store: KeyValueStore | undefined, settings: CodeSettings): void {
  if (!fontOk(settings.fontSize))
    throw new RangeError(`text size must be ${FONT_SIZE.min}–${FONT_SIZE.max} px, got ${settings.fontSize}`);
  if (!tabOk(settings.tabSize)) throw new RangeError(`tab size must be one of ${TAB_SIZES.join(", ")}`);
  store?.setItem(KEY, JSON.stringify(settings));
}

/** CodeMirror's form of `s`. */
export function codeExtensions(s: CodeSettings): Extension {
  return [
    EditorState.tabSize.of(s.tabSize),
    indentUnit.of(s.insertSpaces ? " ".repeat(s.tabSize) : "\t"),
    EditorView.theme({ "&": { fontSize: `${s.fontSize}px` } }),
    s.wordWrap ? EditorView.lineWrapping : [],
    s.showWhitespace ? highlightWhitespace() : [],
  ];
}

/** The user's code settings and their setter (which stores them). */
export function useCodeSettings(store: KeyValueStore | undefined = browserStore()) {
  const [code, setStored] = useState(() => loadCode(store));
  const setCode = useCallback(
    (next: CodeSettings) => {
      saveCode(store, next);
      setStored(next);
    },
    [store],
  );
  return { code, setCode };
}
