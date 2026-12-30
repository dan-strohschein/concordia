// The keyboard while the game plays: a click in the picture gives the keys to the game
// (`input.inject`); Esc, a click or focus elsewhere, another tab or stopping gives them back.
import { type RefObject, useCallback, useEffect, useState } from "react";

import type { InputEvent } from "../api/generated/InputEvent";
import { EDITOR_ACTOR, type EditorSession } from "../engine/session";
import { gameKey, HeldKeys, isShortcut } from "./gameKeys";

interface Options {
  session: EditorSession;
  /** The picture. */
  slot: RefObject<HTMLElement | null>;
  /** The game plays and its picture shows. */
  playing: boolean;
  /** True while the camera flies: its keys steer the camera. */
  flying: RefObject<boolean>;
}

/** Whether the game has the keyboard, and `take` to give it (a click in the picture). */
export function useGameKeys({ session, slot, playing, flying }: Options) {
  const [taken, setTaken] = useState(false);
  // Stopping or leaving the tab gives the keys back, also for the next play.
  if (taken && !playing) setTaken(false);
  const on = taken && playing;

  useEffect(() => {
    if (!on) return;
    const held = new HeldKeys();
    const mac = /Mac/.test(navigator.userAgent);
    const send = (events: InputEvent[]) => {
      if (events.length === 0) return;
      const params = { events: events.map((event) => ({ event })), actor: EDITOR_ACTOR };
      // Another client may stop the game between the press and the call.
      session.call("input.inject", params).catch((e: unknown) => console.warn("key not sent to the game", e));
    };
    const letGo = () => send(held.clear());
    const onKey = (e: KeyboardEvent) => {
      // macOS sends no releases while ⌘ is down, so a shortcut lets go of the held keys.
      if (isShortcut(e, mac) || flying.current) return letGo();
      e.preventDefault();
      e.stopImmediatePropagation();
      if (e.code === "Escape") {
        if (e.type === "keydown") setTaken(false);
        return;
      }
      const key = gameKey(e.code);
      if (key === undefined) return;
      const event = e.type === "keydown" ? held.down(key) : held.up(key);
      if (event !== undefined) send([event]);
    };
    const onElsewhere = (e: Event) => {
      if (!(e.target instanceof Node && slot.current?.contains(e.target))) setTaken(false);
    };
    // Capture: the game's keys never reach the editor's own shortcuts.
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("keyup", onKey, true);
    window.addEventListener("mousedown", onElsewhere, true);
    document.addEventListener("focusin", onElsewhere);
    window.addEventListener("blur", letGo);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("keyup", onKey, true);
      window.removeEventListener("mousedown", onElsewhere, true);
      document.removeEventListener("focusin", onElsewhere);
      window.removeEventListener("blur", letGo);
      letGo();
    };
  }, [on, session, slot, flying]);

  const take = useCallback(() => {
    if (!playing) return;
    // The button or field used last must not hear the game's keys.
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    setTaken(true);
  }, [playing]);
  return { taken: on, take };
}
