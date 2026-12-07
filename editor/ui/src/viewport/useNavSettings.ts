// The user's navigation settings (ADR-0383): loaded and saved per user, and sent to the desktop
// shell, whose native input applies them too.
import { invoke, isTauri } from "@tauri-apps/api/core";
import { useCallback, useEffect, useState } from "react";

import { browserStore, type KeyValueStore } from "../files/recent";
import { loadNav, type NavSettings, saveNav, shellNav } from "./navSettings";

/** Sends the settings to the desktop shell; nothing in a browser. */
export function shellPush(settings: NavSettings): Promise<void> {
  return isTauri() ? invoke("set_nav_settings", { settings: shellNav(settings) }) : Promise.resolve();
}

export function useNavSettings(
  store: KeyValueStore | undefined = browserStore(),
  push: (s: NavSettings) => Promise<void> = shellPush,
) {
  const [nav, setStored] = useState(() => loadNav(store));
  useEffect(() => {
    push(nav).catch((e: unknown) => console.warn("navigation settings not sent to the shell:", e));
  }, [nav, push]);
  const setNav = useCallback(
    (next: NavSettings) => {
      saveNav(store, next);
      setStored(next);
    },
    [store],
  );
  return { nav, setNav };
}
