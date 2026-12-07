// Editor → Settings… (ADR-0383): per-user editor settings. Changes apply at once.
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { DEFAULT_NAV, FLY_SPEED, type NavSettings, SENSITIVITY, type Swipe, SWIPES } from "../viewport/navSettings";
import "./shell.css";

interface Props {
  nav: NavSettings;
  onChange: (next: NavSettings) => void;
  onClose: () => void;
}

const SLIDERS = [
  ["zoomSensitivity", "Zoom sensitivity"],
  ["orbitSensitivity", "Orbit sensitivity"],
  ["panSensitivity", "Pan sensitivity"],
] as const;

const SWIPE_LABELS: Record<Swipe, string> = { pan: "Pans", zoom: "Zooms", orbit: "Orbits" };

export function EditorSettings({ nav, onChange, onClose }: Props) {
  return (
    <Dialog
      label="Editor Settings"
      onCancel={onClose}
      actions={
        <>
          <Button onClick={() => onChange(DEFAULT_NAV)}>Reset to defaults</Button>
          <Button variant="primary" onClick={onClose}>
            Done
          </Button>
        </>
      }
    >
      <h2 className="cn-settings-heading">Viewport</h2>
      {SLIDERS.map(([key, label]) => (
        <label key={key} className="cn-settings-row">
          <span>{label}</span>
          <input
            type="range"
            aria-label={label}
            min={SENSITIVITY.min}
            max={SENSITIVITY.max}
            step={0.1}
            value={nav[key]}
            onChange={(e) => {
              const value = Number(e.target.value);
              if (Number.isFinite(value)) onChange({ ...nav, [key]: value });
            }}
          />
          <output>{nav[key].toFixed(1)}×</output>
        </label>
      ))}
      <label className="cn-settings-row">
        <span>Fly speed</span>
        <input
          type="range"
          aria-label="Fly speed"
          min={FLY_SPEED.min}
          max={FLY_SPEED.max}
          step={0.5}
          value={nav.flySpeed}
          onChange={(e) => {
            const value = Number(e.target.value);
            if (Number.isFinite(value)) onChange({ ...nav, flySpeed: value });
          }}
        />
        <output>{nav.flySpeed.toFixed(1)} m/s</output>
      </label>
      <label className="cn-settings-row">
        <span>Trackpad swipe</span>
        <select
          className="cn-field"
          aria-label="Trackpad swipe"
          value={nav.trackpadSwipe}
          onChange={(e) => {
            const swipe = SWIPES.find((s) => s === e.target.value);
            if (swipe !== undefined) onChange({ ...nav, trackpadSwipe: swipe });
          }}
        >
          {SWIPES.map((s) => (
            <option key={s} value={s}>
              {SWIPE_LABELS[s]}
            </option>
          ))}
        </select>
      </label>
      <label className="cn-settings-row">
        <span>Invert zoom</span>
        <input
          type="checkbox"
          aria-label="Invert zoom"
          checked={nav.invertZoom}
          onChange={(e) => onChange({ ...nav, invertZoom: e.target.checked })}
        />
      </label>
    </Dialog>
  );
}
