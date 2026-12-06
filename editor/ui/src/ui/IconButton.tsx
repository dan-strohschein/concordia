// A button that is only an icon: its label is required, as its accessible name and tooltip.
import { useCue } from "../sound/context";
import { Icon, type IconName } from "../icons/Icon";
import "./styles";

interface Props {
  icon: IconName;
  label: string;
  onClick: () => void;
  /** A toggle's state (View options, tools); leave out for a plain action. */
  pressed?: boolean;
  agent?: boolean;
  disabled?: boolean;
}

/** An icon-only button with a required label. */
export function IconButton({ icon, label, onClick, pressed, agent = false, disabled = false }: Props) {
  const cue = useCue();
  return (
    <button
      type="button"
      className="cn-iconbtn"
      aria-label={label}
      title={label}
      aria-pressed={pressed}
      disabled={disabled}
      data-effect={agent ? "glow" : "edge"}
      data-agent={agent ? "true" : undefined}
      onPointerEnter={() => cue("hover")}
      onClick={() => {
        cue("click");
        onClick();
      }}
    >
      <Icon name={icon} agent={agent} />
    </button>
  );
}
