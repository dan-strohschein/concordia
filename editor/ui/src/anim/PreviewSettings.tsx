// Preview Scene Settings (M20 20.5): how the viewport's little world looks (lighting, background,
// floor, skeleton) and how fast playback runs. Nothing here is saved with the clip.
import "../ui/styles";
import type { SceneSettings } from "./clip";

interface Props {
  scene: SceneSettings;
  /** Changes some settings (merged into the latest ones). */
  onScene: (change: Partial<SceneSettings>) => void;
  speed: number;
  onSpeed: (speed: number) => void;
}

const SPEEDS = [0.1, 0.25, 0.5, 1, 1.5, 2, 5, 10];

export function PreviewSettings({ scene, onScene, speed, onSpeed }: Props) {
  const choice = <K extends "lighting" | "background">(
    key: K,
    label: string,
    options: [SceneSettings[K], string][],
  ) => (
    <div className="cn-anim-setting cn-anim-setting-stack">
      <span>{label}</span>
      <div role="radiogroup" aria-label={label} className="cn-mat-segment">
        {options.map(([value, text]) => (
          <button
            key={value}
            role="radio"
            aria-checked={scene[key] === value}
            onClick={() => onScene({ [key]: value })}
          >
            {text}
          </button>
        ))}
      </div>
    </div>
  );
  return (
    <div className="cn-anim-settings">
      {choice("lighting", "Lighting", [
        ["studio", "Studio"],
        ["outdoor", "Outdoor"],
        ["night", "Night"],
      ])}
      {choice("background", "Background", [
        ["sky", "Sky"],
        ["dark", "Dark"],
        ["checker", "Checker"],
      ])}
      <label className="cn-anim-setting">
        <span>Floor</span>
        <input type="checkbox" checked={scene.floor} onChange={(e) => onScene({ floor: e.target.checked })} />
      </label>
      <label className="cn-anim-setting">
        <span>Show Bones</span>
        <input type="checkbox" checked={scene.bones} onChange={(e) => onScene({ bones: e.target.checked })} />
      </label>
      <label className="cn-anim-setting">
        <span>Playback Speed</span>
        <select aria-label="Playback Speed" value={String(speed)} onChange={(e) => onSpeed(Number(e.target.value))}>
          {SPEEDS.map((s) => (
            <option key={s} value={String(s)}>
              {s}×
            </option>
          ))}
        </select>
      </label>
    </div>
  );
}
