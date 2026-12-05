// A small coloured label: an agent's role, a count, a status.
import "./styles";

// A colour the badge accepts: `#rgb`..`#rrggbbaa` (a roster colour) or a theme variable.
const COLOUR = /^(#[0-9a-fA-F]{3,8}|var\(--c-[a-z]+\))$/;

interface Props {
  /** The roster's colour or a `var(--c-…)`; anything else falls back to the default. */
  colour?: string | undefined;
  label?: string;
  title?: string;
  children: React.ReactNode;
}

/** A badge tinted with `colour`. */
export function Badge({ colour, label, title, children }: Props) {
  const style =
    colour !== undefined && COLOUR.test(colour) ? ({ "--badge": colour } as React.CSSProperties) : undefined;
  return (
    <span className="cn-badge" style={style} aria-label={label} title={title}>
      {children}
    </span>
  );
}
