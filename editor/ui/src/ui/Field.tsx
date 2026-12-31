// A text box with a draft value: Enter or blur commits through `parse`, Escape reverts.
import "./styles";
import { useDraft } from "./useDraft";

interface Props {
  label: string;
  shown: string;
  /** The value to commit, or `undefined` when the text isn't valid (nothing is committed). */
  parse: (text: string) => unknown;
  onCommit: (value: unknown) => void;
  style?: React.CSSProperties | undefined;
  placeholder?: string | undefined;
}

/** One gesture is one commit: typing alone commits nothing. */
export function DraftField({ label, shown, parse, onCommit, style, placeholder }: Props) {
  const draft = useDraft(shown);
  const commit = () => {
    const parsed = parse(draft.text);
    if (parsed === undefined || draft.text === shown) return draft.drop();
    draft.sent();
    onCommit(parsed);
  };
  return (
    <input
      className="cn-field"
      aria-label={label}
      value={draft.text}
      placeholder={placeholder}
      style={{ width: "100%", ...style }}
      onChange={(e) => draft.type(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === "Enter") commit();
        if (e.key === "Escape") draft.drop();
      }}
    />
  );
}
