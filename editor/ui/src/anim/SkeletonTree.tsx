// The Skeleton Tree (M20 20.5): the preview model's bones in joint order, with search and the gear
// menu's bone filters. Selecting a bone here highlights it in the viewport, and picking one there
// selects it here. Only the rows in view are rendered, so large skeletons stay quick.
import { useEffect, useMemo, useRef, useState } from "react";

import { Icon } from "../icons/Icon";
import { rowWindow, scrollToShow } from "../outliner/rows";
import { dropdown, MenuList, useDismiss } from "../ui/Menu";
import "../ui/styles";
import { BONE_FILTERS, type BoneFilter, type SkeletonBone, skeletonRows } from "./skeleton";

/** Each row's height in px (the window maths needs it fixed). */
export const BONE_ROW = 20;

interface Props {
  bones: readonly SkeletonBone[];
  /** Bones the clip animates (the Animated filter, and a mark on the row). */
  animated: ReadonlySet<string>;
  selected?: string | undefined;
  onSelect: (bone: string | undefined) => void;
}

export function SkeletonTree({ bones, animated, selected, onSelect }: Props) {
  const [search, setSearch] = useState("");
  const [filter, setFilter] = useState<BoneFilter>("all");
  const [menu, setMenu] = useState(false);
  const menuRoot = useRef<HTMLDivElement>(null);
  useDismiss(menuRoot, menu, () => setMenu(false));
  const list = useRef<HTMLDivElement>(null);
  const [scroll, setScroll] = useState({ top: 0, height: 400 });
  const rows = useMemo(() => skeletonRows(bones, filter, search, animated), [bones, filter, search, animated]);
  const { start, end } = rowWindow({
    count: rows.length,
    scrollTop: scroll.top,
    height: scroll.height,
    rowHeight: BONE_ROW,
    overscan: 8,
  });

  useEffect(() => {
    const el = list.current;
    if (el === null || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => setScroll((s) => ({ ...s, height: el.clientHeight || s.height })));
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  // A bone picked in the viewport scrolls into view.
  useEffect(() => {
    const el = list.current;
    if (el === null || selected === undefined) return;
    const index = rows.findIndex((r) => r.node.id === selected);
    const top = scrollToShow({ index, scrollTop: el.scrollTop, height: el.clientHeight, rowHeight: BONE_ROW });
    if (top !== undefined) el.scrollTop = top;
  }, [selected, rows]);

  return (
    <div className="cn-skel">
      <div className="cn-skel-bar">
        <input
          type="search"
          aria-label="Search Skeleton Tree"
          placeholder="Search…"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
        />
        <div ref={menuRoot} style={{ position: "relative" }}>
          <button
            type="button"
            className="cn-iconbtn"
            aria-label="Bone filters"
            title="Bone filters"
            aria-haspopup="menu"
            aria-expanded={menu}
            onClick={() => setMenu(!menu)}
          >
            <Icon name="settings" size={14} />
          </button>
          {menu && (
            <MenuList
              label="Bone filters"
              style={{ ...dropdown, left: "auto", right: 0 }}
              onDone={() => setMenu(false)}
              items={BONE_FILTERS.map(([value, label]) => ({
                label,
                checked: filter === value,
                run: () => setFilter(value),
              }))}
            />
          )}
        </div>
      </div>
      <div
        ref={list}
        role="tree"
        aria-label="Skeleton Tree"
        className="cn-skel-list"
        onScroll={(e) => setScroll({ top: e.currentTarget.scrollTop, height: e.currentTarget.clientHeight || 400 })}
      >
        <div style={{ height: rows.length * BONE_ROW, position: "relative" }}>
          {rows.slice(start, end).map((row, i) => {
            const bone = row.node.id;
            return (
              <div
                key={bone}
                role="treeitem"
                aria-level={row.depth + 1}
                aria-selected={bone === selected}
                aria-label={bone}
                className="cn-row"
                data-selected={bone === selected}
                style={{
                  position: "absolute",
                  top: (start + i) * BONE_ROW,
                  height: BONE_ROW,
                  left: 0,
                  right: 0,
                  paddingLeft: 6 + row.depth * 12,
                }}
                onClick={() => onSelect(bone === selected ? undefined : bone)}
              >
                <Icon name="rig" size={12} />
                <span className="cn-row-label">{bone}</span>
                {animated.has(bone) && <span className="cn-skel-keyed" title="Animated by this clip" />}
              </div>
            );
          })}
        </div>
        {rows.length === 0 && (
          <p className="cn-anim-empty">{bones.length === 0 ? "No skeleton." : "No bones match."}</p>
        )}
      </div>
    </div>
  );
}
