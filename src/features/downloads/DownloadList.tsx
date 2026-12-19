import type { DownloadId, DownloadSummary } from "@contracts";
import { type KeyboardEvent, type RefObject, useEffect, useMemo, useRef, useState } from "react";
import { openDetails } from "@/features/download-details/store";
import { useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { Checkbox } from "@/shared/ui/checkbox";
import { DownloadRow } from "./DownloadRow";
import type { RowEnv } from "./use-download-actions";
import { useWindowedList } from "./use-windowed-list";

// Typical row with a progress bar; real heights are measured once rendered.
const ROW_ESTIMATE = 74;

const STEP: Record<string, (i: number, last: number) => number> = {
  ArrowDown: (i) => i + 1,
  ArrowUp: (i) => i - 1,
  Home: () => 0,
  End: (_, last) => last,
};

interface KeyboardOptions {
  items: readonly DownloadSummary[];
  listRef: RefObject<HTMLUListElement | null>;
  setActive: (index: number) => void;
  scrollToIndex: (index: number) => void;
  onToggle: (id: DownloadId) => void;
}

/**
 * Roving focus over rows: ↑/↓/Home/End move it (scrolling the row in), Enter opens the details drawer,
 * Space toggles the row's checkbox (DES-2).
 */
function useRowKeyboard({ items, listRef, setActive, scrollToIndex, onToggle }: KeyboardOptions) {
  const focusNext = useRef<number | null>(null);

  // Focus after the render that mounted the target row.
  useEffect(() => {
    if (focusNext.current === null) return;
    listRef.current
      ?.querySelector<HTMLElement>(`li[data-index="${focusNext.current}"]`)
      ?.focus({ preventScroll: true });
    focusNext.current = null;
  });

  const onKeyDown = (e: KeyboardEvent<HTMLUListElement>) => {
    const row = e.target as HTMLElement;
    if (!row.matches("li[data-index]")) return;
    const index = Number(row.dataset.index);
    const item = items[index];
    if (e.key === "Enter" && item) openDetails(item.id, row);
    else if (e.key === " " && item) onToggle(item.id);
    else if (STEP[e.key]) {
      const next = Math.max(0, Math.min(items.length - 1, STEP[e.key](index, items.length - 1)));
      setActive(next);
      scrollToIndex(next);
      focusNext.current = next;
    } else return;
    e.preventDefault();
  };
  return onKeyDown;
}

/** Row checkbox: its own hit target (a label, so the body click that opens the drawer skips it). */
function SelectBox({ d, checked, onToggle }: { d: DownloadSummary; checked: boolean; onToggle: () => void }) {
  const { t } = useT();
  return (
    // biome-ignore lint/a11y/noLabelWithoutControl: Checkbox renders the native input inside this label.
    <label className="-m-2 grid cursor-pointer place-items-center p-2">
      <Checkbox aria-label={t("dl.select", { name: d.name })} checked={checked} onChange={onToggle} />
    </label>
  );
}

interface DownloadListProps {
  items: readonly DownloadSummary[];
  env: RowEnv;
  label: string;
  selected: ReadonlySet<DownloadId>;
  onToggle: (id: DownloadId) => void;
}

/** Windowed download list (1 000+ items): only rows near the viewport are mounted; keyboard paths kept. */
export function DownloadList({ items, env, label, selected, onToggle }: DownloadListProps) {
  const keys = useMemo(() => items.map((d) => d.id), [items]);
  const [active, setActive] = useState(0);
  const activeIndex = Math.min(active, items.length - 1);
  const win = useWindowedList({ keys, estimate: ROW_ESTIMATE, pinned: activeIndex });
  const onKeyDown = useRowKeyboard({
    items,
    listRef: win.listRef,
    setActive,
    scrollToIndex: win.scrollToIndex,
    onToggle,
  });

  return (
    <ul
      ref={win.listRef}
      aria-label={label}
      onKeyDown={onKeyDown}
      className="relative m-0 list-none p-0"
      style={{ height: win.total }}
    >
      {win.rows.map(({ index, top }) => {
        const d = items[index];
        const checked = selected.has(d.id);
        return (
          <li
            key={d.id}
            ref={win.measure}
            data-key={d.id}
            data-index={index}
            aria-posinset={index + 1}
            aria-setsize={items.length}
            tabIndex={index === activeIndex ? 0 : -1}
            onFocus={() => setActive(index)}
            style={{ top }}
            className={cn(
              "absolute inset-x-0 border-line outline-offset-[-2px]",
              index > 0 && "border-t",
              index === items.length - 1 && "overflow-hidden rounded-b-lg",
              checked && "bg-hover",
            )}
          >
            <DownloadRow
              d={d}
              env={env}
              leading={<SelectBox d={d} checked={checked} onToggle={() => onToggle(d.id)} />}
            />
          </li>
        );
      })}
    </ul>
  );
}
