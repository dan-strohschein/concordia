// The Editor menu's sound entries: master switch, interface ticks and three volume levels.
import type { MenuItem } from "../ui/Menu";
import type { SoundSettings } from "./settings";

const VOLUMES = [
  ["low", 0.3],
  ["medium", 0.6],
  ["high", 1],
] as const;

/** Menu items that show `settings` and change them through `set`. */
export function soundMenuItems(
  settings: SoundSettings,
  set: (next: SoundSettings) => void,
): (MenuItem | "separator")[] {
  return [
    { label: "Sound", checked: settings.enabled, run: () => set({ ...settings, enabled: !settings.enabled }) },
    {
      label: "Interface ticks",
      checked: settings.ticks,
      enabled: settings.enabled,
      run: () => set({ ...settings, ticks: !settings.ticks }),
    },
    "separator",
    ...VOLUMES.map(([name, volume]) => ({
      label: `Volume: ${name}`,
      checked: settings.volume === volume,
      enabled: settings.enabled,
      run: () => set({ ...settings, volume }),
    })),
  ];
}
