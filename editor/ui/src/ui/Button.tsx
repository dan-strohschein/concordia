// A text button: plain (ion edge), primary (adds the scan sweep) or danger; agent buttons glow violet.
import { classes } from "./styles";

type Native = Omit<React.ButtonHTMLAttributes<HTMLButtonElement>, "type">;

export interface ButtonProps extends Native {
  variant?: "plain" | "primary" | "danger";
  /** For an action that is an agent's, or acts on an agent's work. */
  agent?: boolean;
  type?: "button" | "submit";
}

/** The editor's button. */
export function Button({ variant = "plain", agent = false, type = "button", className, ...rest }: ButtonProps) {
  const effect = agent ? "glow" : variant === "primary" ? "edge sweep" : "edge";
  return (
    <button
      {...rest}
      type={type}
      className={classes("cn-btn", className)}
      data-variant={variant}
      data-effect={effect}
      data-agent={agent ? "true" : undefined}
    />
  );
}
