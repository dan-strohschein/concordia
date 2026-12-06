// The editor's sound: one player, unlocked by the first gesture, sounding engine events and the
// crew's refused calls; settings persist per viewer.
import { useCallback, useEffect, useState } from "react";

import type { EditorSession } from "../engine/session";
import { browserStore, type KeyValueStore } from "../files/recent";
import { SoundBindings } from "./bindings";
import type { CueName } from "./cues";
import { type AudioLike, SoundPlayer } from "./player";
import { loadSound, saveSound, type SoundSettings } from "./settings";

const webAudio = (): AudioLike | undefined =>
  typeof AudioContext === "undefined" ? undefined : (new AudioContext() as unknown as AudioLike);

/** The player wired to `session`; `cue` is what the building blocks call. */
export function useSound(
  session: EditorSession,
  makeAudio: () => AudioLike | undefined = webAudio,
  store: KeyValueStore | undefined = browserStore(),
) {
  const [settings, setStored] = useState(() => loadSound(store));
  const [player] = useState(() => new SoundPlayer(makeAudio, settings));
  const setSettings = useCallback(
    (next: SoundSettings) => {
      saveSound(store, next);
      player.configure(next);
      setStored(next);
    },
    [store, player],
  );
  useEffect(() => {
    const unlock = () => player.unlock();
    window.addEventListener("pointerdown", unlock, { once: true });
    window.addEventListener("keydown", unlock, { once: true });
    return () => {
      window.removeEventListener("pointerdown", unlock);
      window.removeEventListener("keydown", unlock);
    };
  }, [player]);
  useEffect(() => {
    const bindings = new SoundBindings((c) => void player.play(c), Date.now);
    const stopEvents = session.onEvent((e) => bindings.event(e));
    const stopRefused = session.onRefused(() => bindings.refused());
    return () => {
      stopEvents();
      stopRefused();
    };
  }, [session, player]);
  const cue = useCallback((c: CueName) => void player.play(c), [player]);
  return { settings, setSettings, cue };
}
