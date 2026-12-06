// A tab strip: click or arrow keys activate a tab; closable tabs have their own close button.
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
}

interface Props {
  label: string;
  tabs: readonly TabItem[];
  active: string | undefined;
  onActivate: (id: string) => void;
  onClose?: (id: string) => void;
}

/** The tab strip (the panels themselves are the caller's). */
export function Tabs({ label, tabs, active, onActivate, onClose }: Props) {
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
        <div key={tab.id} className="cn-tab" data-active={tab.id === active}>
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
            onPointerEnter={() => cue("hover")}
            onClick={() => {
              cue("click");
              onActivate(tab.id);
            }}
            onKeyDown={(e) => {
              if (e.key === "ArrowRight") step(i, 1);
              if (e.key === "ArrowLeft") step(i, -1);
            }}
          >
            {tab.icon !== undefined && <Icon name={tab.icon} size={14} />}
            {tab.label}
            {tab.agent === true && <span data-presence="" title="An agent is working here" />}
          </button>
          {tab.closable === true && onClose !== undefined && (
            <button
              type="button"
              className="cn-tab-close"
              aria-label={`Close ${tab.label}`}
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
