// A tab strip: click or arrow keys activate a tab; closable tabs have their own close button and,
// when the strip takes `onMove`, move by drag or Ctrl+Shift+arrow (pinned, unclosable tabs stay put).
import { useCue } from "../sound/context";
import { useRef } from "react";

import { Icon, type IconName } from "../icons/Icon";
import "./styles";

/** One tab. */
export interface TabItem {
  id: string;
  label: string;
  icon?: IconName;
  /** An agent is working in this tab's document: shows the presence dot. */
  agent?: boolean;
  closable?: boolean;
  /** Unsaved changes: a dot stands in for the close button until hovered. */
  dirty?: boolean;
}

interface Props {
  label: string;
  tabs: readonly TabItem[];
  active: string | undefined;
  onActivate: (id: string) => void;
  onClose?: (id: string) => void;
  /** Moves tab `id` to index `to`; only closable tabs move. */
  onMove?: (id: string, to: number) => void;
}

const DRAG = "application/x-concordia-tab";

/** The tab strip (the panels themselves are the caller's). */
export function Tabs({ label, tabs, active, onActivate, onClose, onMove }: Props) {
  const cue = useCue();
  const buttons = useRef(new Map<string, HTMLButtonElement>());
  const step = (from: number, by: number) => {
    const next = tabs[(from + by + tabs.length) % tabs.length];
    if (next === undefined) return;
    onActivate(next.id);
    buttons.current.get(next.id)?.focus();
  };
  return (
    <div role="tablist" aria-label={label} className="cn-tabs">
      {tabs.map((tab, i) => (
        <div key={tab.id} className="cn-tab" data-active={tab.id === active} data-dirty={tab.dirty === true}>
          <button
            ref={(el) => {
              if (el) buttons.current.set(tab.id, el);
              else buttons.current.delete(tab.id);
            }}
            type="button"
            role="tab"
            aria-selected={tab.id === active}
            tabIndex={tab.id === active ? 0 : -1}
            data-effect="lock"
            draggable={onMove !== undefined && tab.closable === true}
            onDragStart={(e) => e.dataTransfer.setData(DRAG, tab.id)}
            onDragOver={(e) => {
              if (onMove !== undefined && e.dataTransfer.types.includes(DRAG)) e.preventDefault();
            }}
            onDrop={(e) => {
              const id = e.dataTransfer.getData(DRAG);
              if (onMove === undefined || id === "" || id === tab.id) return;
              e.preventDefault();
              onMove(id, i);
            }}
            onPointerEnter={() => cue("hover")}
            onClick={() => {
              cue("click");
              onActivate(tab.id);
            }}
            onKeyDown={(e) => {
              const by = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
              if (by === 0) return;
              if (e.ctrlKey && e.shiftKey) {
                if (onMove !== undefined && tab.closable === true) onMove(tab.id, i + by);
                return;
              }
              step(i, by);
            }}
          >
            {tab.icon !== undefined && <Icon name={tab.icon} size={14} />}
            {tab.label}
            {tab.agent === true && <span data-presence="" aria-hidden title="An agent is working here" />}
          </button>
          {tab.closable === true && onClose !== undefined && (
            <button
              type="button"
              className="cn-tab-close"
              aria-label={tab.dirty === true ? `Close ${tab.label} (unsaved)` : `Close ${tab.label}`}
              data-effect="edge"
              onClick={() => {
                cue("click");
                onClose(tab.id);
              }}
            >
              <Icon name="close" size={12} />
            </button>
          )}
        </div>
      ))}
    </div>
  );
}
