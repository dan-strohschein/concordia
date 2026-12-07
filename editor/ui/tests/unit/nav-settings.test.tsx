// Editor settings and viewport navigation (ADR-0383; M18 18.15): zoom follows the scroll distance
// and the user's sensitivity; Editor → Settings… changes it; Help → Viewport Controls names the
// controls.
import { DEFAULT_CODE } from "../../src/code/codeSettings";
import { act, fireEvent, render, renderHook, screen } from "@testing-library/react";
import { vi } from "vitest";

import { EditorSettings } from "../../src/shell/EditorSettings";
import { ViewportControls } from "../../src/shell/ViewportControls";
import {
  DEFAULT_NAV,
  loadNav,
  pinchZoom,
  saveNav,
  scaledDrag,
  wheelMove,
  wheelZoom,
  type NavSettings,
} from "../../src/viewport/navSettings";
import { useNavSettings } from "../../src/viewport/useNavSettings";

class MemoryStore {
  data = new Map<string, string>();
  getItem(k: string) {
    return this.data.get(k) ?? null;
  }
  setItem(k: string, v: string) {
    this.data.set(k, v);
  }
}

const PIXEL = 0;
const LINE = 1;

test("settings_are_kept_per_user_and_fall_back_to_the_defaults", () => {
  const store = new MemoryStore();
  expect(loadNav(store)).toEqual(DEFAULT_NAV);
  const mine: NavSettings = {
    zoomSensitivity: 0.3,
    orbitSensitivity: 2,
    panSensitivity: 1.5,
    invertZoom: true,
    trackpadSwipe: "orbit",
    flySpeed: 12,
  };
  saveNav(store, mine);
  expect(loadNav(store)).toEqual(mine);
  store.setItem(
    "concordia.navigation",
    JSON.stringify({ zoomSensitivity: 99, orbitSensitivity: "fast", trackpadSwipe: "spin" }),
  );
  expect(loadNav(store)).toEqual(DEFAULT_NAV);
  store.setItem("concordia.navigation", "{not json");
  expect(loadNav(store)).toEqual(DEFAULT_NAV);
  expect(loadNav(undefined)).toEqual(DEFAULT_NAV);
  expect(() => saveNav(store, { ...mine, zoomSensitivity: 0 })).toThrow(/zoom sensitivity/);
});

test("zoom_follows_the_scroll_distance_not_the_event_count", () => {
  // 100 pixels (or a wheel's 3 lines) is one step; positive deltaY zooms out.
  expect(wheelZoom({ deltaY: 100, deltaMode: PIXEL }, DEFAULT_NAV)).toBeCloseTo(1);
  expect(wheelZoom({ deltaY: -4, deltaMode: PIXEL }, DEFAULT_NAV)).toBeCloseTo(-0.04);
  expect(wheelZoom({ deltaY: 3, deltaMode: LINE }, DEFAULT_NAV)).toBeCloseTo(1);
  expect(wheelZoom({ deltaY: 0, deltaMode: PIXEL }, DEFAULT_NAV)).toBeUndefined();
  expect(wheelZoom({ deltaY: Number.NaN, deltaMode: PIXEL }, DEFAULT_NAV)).toBeUndefined();
  const gentle = { ...DEFAULT_NAV, zoomSensitivity: 0.25, invertZoom: true };
  expect(wheelZoom({ deltaY: 100, deltaMode: PIXEL }, gentle)).toBeCloseTo(-0.25);
});

test("drags_scale_by_their_sensitivity", () => {
  expect(scaledDrag([10, -4], 2)).toEqual([20, -8]);
  expect(scaledDrag([10, -4], 0.5)).toEqual([5, -2]);
});

test("the_settings_dialog_changes_and_resets_the_viewport_settings", () => {
  const onChange = vi.fn();
  const onClose = vi.fn();
  const mine = { ...DEFAULT_NAV, zoomSensitivity: 0.4 };
  render(
    <EditorSettings
      nav={mine}
      onChange={onChange}
      code={DEFAULT_CODE}
      onCodeChange={() => undefined}
      onClose={onClose}
    />,
  );
  const zoom = screen.getByRole("slider", { name: /Zoom sensitivity/ });
  expect((zoom as HTMLInputElement).value).toBe("0.4");
  fireEvent.change(zoom, { target: { value: "0.2" } });
  expect(onChange).toHaveBeenLastCalledWith({ ...mine, zoomSensitivity: 0.2 });
  fireEvent.click(screen.getByRole("checkbox", { name: /Invert zoom/ }));
  expect(onChange).toHaveBeenLastCalledWith({ ...mine, invertZoom: true });
  expect(screen.getByRole("slider", { name: /Orbit sensitivity/ })).toBeTruthy();
  expect(screen.getByRole("slider", { name: /Pan sensitivity/ })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Reset to defaults" }));
  expect(onChange).toHaveBeenLastCalledWith(DEFAULT_NAV);
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
  expect(onClose).toHaveBeenCalled();
});

test("the_viewport_controls_name_orbit_pan_zoom_and_focus", () => {
  render(<ViewportControls onClose={() => undefined} />);
  const text = screen.getByRole("dialog", { name: "Viewport Controls" }).textContent ?? "";
  for (const move of ["Orbit", "Pan", "Zoom", "Focus"]) expect(text).toContain(move);
  expect(text).toMatch(/Middle-drag/);
  expect(text).toMatch(/Alt \+ left-drag/);
  expect(text).toMatch(/Editor → Settings/);
});

test("the_settings_are_saved_and_sent_to_the_shell_at_start_and_on_change", () => {
  const store = new MemoryStore();
  saveNav(store, { ...DEFAULT_NAV, zoomSensitivity: 0.5 });
  const push = vi.fn(() => Promise.resolve());
  const { result } = renderHook(() => useNavSettings(store, push));
  expect(result.current.nav.zoomSensitivity).toBe(0.5);
  expect(push).toHaveBeenLastCalledWith({ ...DEFAULT_NAV, zoomSensitivity: 0.5 });
  act(() => result.current.setNav({ ...DEFAULT_NAV, panSensitivity: 2 }));
  expect(loadNav(store).panSensitivity).toBe(2);
  expect(push).toHaveBeenLastCalledWith({ ...DEFAULT_NAV, panSensitivity: 2 });
});

const wheel = (deltaX: number, deltaY: number, more: Partial<{ deltaMode: number; ctrlKey: boolean }> = {}) => ({
  deltaX,
  deltaY,
  deltaMode: PIXEL,
  ctrlKey: false,
  ...more,
});

test("a_trackpad_swipe_pans_by_default_and_a_wheel_zooms", () => {
  // Fractional or sideways pixel deltas are a trackpad; the scene follows the fingers.
  expect(wheelMove(wheel(6, -4.5), DEFAULT_NAV)).toEqual({ pan: [-6, 4.5] });
  // A wheel notch (whole pixels, no sideways movement) zooms.
  expect(wheelMove(wheel(0, 100), DEFAULT_NAV)).toEqual({ zoom: 1 });
  expect(wheelMove(wheel(0, 3, { deltaMode: LINE }), DEFAULT_NAV)).toEqual({ zoom: 1 });
  expect(wheelMove(wheel(0, 0), DEFAULT_NAV)).toBeUndefined();
  const orbit = { ...DEFAULT_NAV, trackpadSwipe: "orbit" as const, orbitSensitivity: 2 };
  expect(wheelMove(wheel(6, -4.5), orbit)).toEqual({ orbit: [-12, 9] });
  const zoom = { ...DEFAULT_NAV, trackpadSwipe: "zoom" as const };
  expect(wheelMove(wheel(3, 50.5), zoom)?.zoom).toBeCloseTo(0.505);
});

test("pinching_zooms_with_the_fingers", () => {
  // Spreading the fingers by 10% is one step in, as in the native shell.
  expect(pinchZoom(1.1, DEFAULT_NAV)).toBeCloseTo(-1);
  expect(pinchZoom(1 / 1.1, DEFAULT_NAV)).toBeCloseTo(1);
  expect(pinchZoom(1, DEFAULT_NAV)).toBeUndefined();
  expect(pinchZoom(0, DEFAULT_NAV)).toBeUndefined();
  expect(pinchZoom(Number.NaN, DEFAULT_NAV)).toBeUndefined();
  // Browsers report a pinch as Ctrl + wheel: a scale of exp(-deltaY / 100).
  const pinch = wheelMove(wheel(0, -100 * Math.log(1.1), { ctrlKey: true }), DEFAULT_NAV);
  expect(pinch?.zoom).toBeCloseTo(-1);
});

test("the_settings_dialog_picks_what_a_trackpad_swipe_does", () => {
  const onChange = vi.fn();
  render(
    <EditorSettings
      nav={DEFAULT_NAV}
      onChange={onChange}
      code={DEFAULT_CODE}
      onCodeChange={() => undefined}
      onClose={() => undefined}
    />,
  );
  const swipe = screen.getByRole("combobox", { name: /Trackpad swipe/ });
  expect((swipe as HTMLSelectElement).value).toBe("pan");
  fireEvent.change(swipe, { target: { value: "orbit" } });
  expect(onChange).toHaveBeenLastCalledWith({ ...DEFAULT_NAV, trackpadSwipe: "orbit" });
});

test("the_viewport_controls_name_the_trackpad_gestures", () => {
  render(<ViewportControls onClose={() => undefined} />);
  const text = screen.getByRole("dialog", { name: "Viewport Controls" }).textContent ?? "";
  expect(text).toMatch(/two-finger swipe/i);
  expect(text).toMatch(/pinch/i);
});
