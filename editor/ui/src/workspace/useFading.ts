// Marks that fade: ids marked within the last PRESENCE_MS, re-rendering when the newest one fades.
import { useCallback, useEffect, useMemo, useState } from "react";

import { markPresence, type Presence, PRESENCE_MS, present } from "./presence";

/** The ids marked recently, and `mark` to mark more. */
export function useFading() {
  const [seen, setSeen] = useState<Presence>({});
  const [now, setNow] = useState(() => Date.now());
  const mark = useCallback((...ids: string[]) => {
    const at = Date.now();
    setNow(at);
    setSeen((s) => ids.reduce((acc, id) => markPresence(acc, id, at), s));
  }, []);
  const latest = Math.max(0, ...Object.values(seen));
  useEffect(() => {
    if (latest === 0) return;
    const timer = setTimeout(() => setNow(Date.now()), Math.max(0, latest + PRESENCE_MS - Date.now()));
    return () => clearTimeout(timer);
  }, [latest]);
  const ids = useMemo(() => new Set(Object.keys(seen).filter((id) => present(seen, id, now))), [seen, now]);
  return { ids, mark };
}
