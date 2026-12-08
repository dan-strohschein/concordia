// A Help dialog listing controls as [what, how] rows (Viewport Controls, Code Editor Keys).
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import "./shell.css";

interface Props {
  title: string;
  rows: readonly (readonly [string, string])[];
  note?: string;
  onClose: () => void;
}

export function KeysDialog({ title, rows, note, onClose }: Props) {
  return (
    <Dialog
      label={title}
      onCancel={onClose}
      actions={
        <Button variant="primary" onClick={onClose}>
          Done
        </Button>
      }
    >
      <h2 className="cn-settings-heading">{title}</h2>
      <dl className="cn-controls">
        {rows.map(([what, how]) => (
          <div key={what}>
            <dt>{what}</dt>
            <dd>{how}</dd>
          </div>
        ))}
      </dl>
      {note !== undefined && <p className="cn-settings-note">{note}</p>}
    </Dialog>
  );
}
