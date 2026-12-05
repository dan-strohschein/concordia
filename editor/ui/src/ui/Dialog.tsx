// A modal dialog: Escape cancels; with `onSubmit` it is a form (Enter submits).
import "./styles";

interface Props {
  label: string;
  onCancel: () => void;
  onSubmit?: () => void;
  actions?: React.ReactNode;
  children: React.ReactNode;
}

/** A modal over a dimmed window. */
export function Dialog({ label, onCancel, onSubmit, actions, children }: Props) {
  const body = (
    <>
      {children}
      {actions !== undefined && <div className="cn-dialog-actions">{actions}</div>}
    </>
  );
  const common = {
    role: "dialog",
    "aria-modal": true,
    "aria-label": label,
    className: "cn-dialog",
    onKeyDown: (e: React.KeyboardEvent) => e.key === "Escape" && onCancel(),
  } as const;
  return (
    <div className="cn-backdrop">
      {onSubmit === undefined ? (
        <div {...common}>{body}</div>
      ) : (
        <form
          {...common}
          onSubmit={(e) => {
            e.preventDefault();
            onSubmit();
          }}
        >
          {body}
        </form>
      )}
    </div>
  );
}
