// Fly mode (ADR-0383; M18 18.17): hold the right button to look around; W/A/S/D move, Q/E go down
// and up, Shift goes faster. The keys only fly while the right button is held.
import { render, screen } from "@testing-library/react";

import { ViewportControls } from "../../src/shell/ViewportControls";
import { FlyKeys, FLY_BOOST, MAX_FLY_STEP_S } from "../../src/viewport/fly";
import { DEFAULT_NAV, loadNav, saveNav, shellNav } from "../../src/viewport/navSettings";

class MemoryStore {
  data = new Map<string, string>();
  getItem(k: string) {
    return this.data.get(k) ?? null;
  }
  setItem(k: string, v: string) {
    this.data.set(k, v);
  }
}

test("held_keys_fly_right_up_and_forward_at_the_set_speed", () => {
  const keys = new FlyKeys();
  expect(keys.step(0.1, false, 5)).toBeUndefined();
  expect(keys.down("w")).toBe(true);
  expect(keys.step(0.1, false, 5)).toEqual([0, 0, 0.5]);
  keys.down("D");
  keys.down("e");
  expect(keys.step(0.1, false, 5)).toEqual([0.5, 0.5, 0.5]);
  keys.up("w");
  keys.down("a");
  keys.down("q");
  // A and D cancel, Q and E cancel: no movement left.
  expect(keys.step(0.1, false, 5)).toBeUndefined();
  keys.clear();
  keys.down("s");
  expect(keys.step(0.1, true, 5)).toEqual([0, 0, -0.5 * FLY_BOOST]);
});

test("other_keys_are_not_flight_keys_and_long_frames_are_capped", () => {
  const keys = new FlyKeys();
  expect(keys.down("f")).toBe(false);
  expect(keys.down("r")).toBe(false);
  keys.down("w");
  // A frame after a stall moves at most MAX_FLY_STEP_S worth.
  expect(keys.step(5, false, 10)).toEqual([0, 0, 10 * MAX_FLY_STEP_S]);
  expect(keys.step(0, false, 10)).toBeUndefined();
  expect(keys.step(Number.NaN, false, 10)).toBeUndefined();
});

test("fly_speed_is_a_setting_the_shell_does_not_need", () => {
  const store = new MemoryStore();
  expect(DEFAULT_NAV.flySpeed).toBe(5);
  saveNav(store, { ...DEFAULT_NAV, flySpeed: 20 });
  expect(loadNav(store).flySpeed).toBe(20);
  expect(() => saveNav(store, { ...DEFAULT_NAV, flySpeed: 0 })).toThrow(/fly speed/);
  store.setItem("concordia.navigation", JSON.stringify({ flySpeed: 1e6 }));
  expect(loadNav(store).flySpeed).toBe(5);
  // The shell's native input checks its fields strictly, so it gets only those it uses.
  expect(Object.keys(shellNav(DEFAULT_NAV)).sort()).toEqual([
    "invertZoom",
    "orbitSensitivity",
    "panSensitivity",
    "trackpadSwipe",
    "zoomSensitivity",
  ]);
});

test("the_viewport_controls_explain_flying", () => {
  render(<ViewportControls onClose={() => undefined} />);
  const text = screen.getByRole("dialog", { name: "Viewport Controls" }).textContent ?? "";
  expect(text).toMatch(/Fly/);
  expect(text).toMatch(/right button/i);
  expect(text).toMatch(/W \/ A \/ S \/ D/);
});
