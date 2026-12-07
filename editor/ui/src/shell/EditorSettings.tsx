// Editor → Settings… (ADR-0383, ADR-0384): per-user editor settings. Changes apply at once.
import { type CodeSettings, DEFAULT_CODE, FONT_SIZE, TAB_SIZES } from "../code/codeSettings";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { DEFAULT_NAV, FLY_SPEED, type NavSettings, SENSITIVITY, type Swipe, SWIPES } from "../viewport/navSettings";
import "./shell.css";

interface Props {
  nav: NavSettings;
  onChange: (next: NavSettings) => void;
  code: CodeSettings;
  onCodeChange: (next: CodeSettings) => void;
  onClose: () => void;
}

const CODE_SWITCHES = [
  ["insertSpaces", "Indent with spaces"],
  ["wordWrap", "Word wrap"],
  ["showWhitespace", "Show whitespace"],
] as const;

const SLIDERS = [
  ["zoomSensitivity", "Zoom sensitivity"],
  ["orbitSensitivity", "Orbit sensitivity"],
  ["panSensitivity", "Pan sensitivity"],
] as const;

const SWIPE_LABELS: Record<Swipe, string> = { pan: "Pans", zoom: "Zooms", orbit: "Orbits" };

export function EditorSettings({ nav, onChange, code, onCodeChange, onClose }: Props) {
  return (
    <Dialog
      label="Editor Settings"
      onCancel={onClose}
      actions={
        <>
          <Button
            onClick={() => {
              onChange(DEFAULT_NAV);
              onCodeChange(DEFAULT_CODE);
            }}
          >
            Reset to defaults
          </Button>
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
      <h2 className="cn-settings-heading">Code</h2>
      <label className="cn-settings-row">
        <span>Text size</span>
        <input
          type="range"
          aria-label="Text size"
          min={FONT_SIZE.min}
          max={FONT_SIZE.max}
          step={1}
          value={code.fontSize}
          onChange={(e) => {
            const value = Number(e.target.value);
            if (Number.isInteger(value)) onCodeChange({ ...code, fontSize: value });
          }}
        />
        <output>{code.fontSize} px</output>
      </label>
      <label className="cn-settings-row">
        <span>Tab size</span>
        <select
          className="cn-field"
          aria-label="Tab size"
          value={code.tabSize}
          onChange={(e) => {
            const size = TAB_SIZES.find((t) => t === Number(e.target.value));
            if (size !== undefined) onCodeChange({ ...code, tabSize: size });
          }}
        >
          {TAB_SIZES.map((t) => (
            <option key={t} value={t}>
              {t}
            </option>
          ))}
        </select>
      </label>
      {CODE_SWITCHES.map(([key, label]) => (
        <label key={key} className="cn-settings-row">
          <span>{label}</span>
          <input
            type="checkbox"
            aria-label={label}
            checked={code[key]}
            onChange={(e) => onCodeChange({ ...code, [key]: e.target.checked })}
          />
        </label>
      ))}
    </Dialog>
  );
}
