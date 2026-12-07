// Fly mode's loop (ADR-0383): from `start` (right button down) to `stop`, held flight keys move
// the camera once per animation frame. `active` tells the viewport's key handler to leave them be.
import { useCallback, useEffect, useMemo, useRef } from "react";

import { FlyKeys } from "./fly";
import type { NavParams } from "./navigate";

export function useFly(navigate: (p: NavParams) => void, speed: number) {
  const active = useRef(false);
  const keys = useMemo(() => new FlyKeys(), []);
  const latest = useRef({ navigate, speed });
  useEffect(() => {
    latest.current = { navigate, speed };
  });
  const stop = useCallback(() => {
    active.current = false;
    keys.clear();
  }, [keys]);
  const start = useCallback(() => {
    if (active.current) return;
    active.current = true;
    keys.clear();
    let boost = false;
    let last = performance.now();
    const onKey = (e: KeyboardEvent) => {
      boost = e.shiftKey;
      if (e.type === "keyup") return keys.up(e.key);
      if (keys.down(e.key)) e.preventDefault();
    };
    const tick = (now: number) => {
      if (!active.current) {
        window.removeEventListener("keydown", onKey);
        window.removeEventListener("keyup", onKey);
        return;
      }
      const step = keys.step((now - last) / 1000, boost, latest.current.speed);
      last = now;
      if (step) latest.current.navigate({ fly: step });
      requestAnimationFrame(tick);
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("keyup", onKey);
    requestAnimationFrame(tick);
  }, [keys]);
  useEffect(() => stop, [stop]);
  return { active, start, stop };
}
