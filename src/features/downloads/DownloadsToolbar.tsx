import type { KeyboardEvent, ReactNode } from "react";
import { ScheduleButton } from "@/features/schedule/ScheduleButton";
import { useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { type DownloadTab, TAB_LABEL, TABS } from "./model";

export const tabId = (base: string, tab: DownloadTab) => `${base}-tab-${tab}`;

interface TabsProps {
  base: string;
  panelId: string;
  tab: DownloadTab;
  counts: Record<DownloadTab, number>;
  onTab: (tab: DownloadTab) => void;
}

/** Tabs with counts (DESIGN §3): underline 2 px on the active one; ←/→/Home/End move and select. */
function Tabs({ base, panelId, tab, counts, onTab }: TabsProps) {
  const { t } = useT();
  const select = (next: DownloadTab) => {
    onTab(next);
    document.getElementById(tabId(base, next))?.focus();
  };
  const onKeyDown = (e: KeyboardEvent) => {
    const i = TABS.indexOf(tab);
    const last = TABS.length - 1;
    const next = { ArrowRight: i + 1, ArrowLeft: i - 1, Home: 0, End: last }[e.key];
    if (next === undefined) return;
    e.preventDefault();
    select(TABS[(next + TABS.length) % TABS.length]);
  };
  return (
    <div role="tablist" aria-label={t("tabs.aria")} onKeyDown={onKeyDown} className="flex gap-0.5 self-end">
      {TABS.map((id) => (
        <button
          key={id}
          id={tabId(base, id)}
          type="button"
          role="tab"
          aria-selected={id === tab}
          aria-controls={panelId}
          tabIndex={id === tab ? 0 : -1}
          onClick={() => onTab(id)}
          className={cn(
            "inline-flex h-10 items-center gap-1.5 border-0 border-transparent border-b-2 bg-transparent px-2.5 font-medium text-[13.5px] text-text-2 hover:text-text",
            id === tab && "border-text text-text",
          )}
        >
          {t(TAB_LABEL[id])}
          <span className="tabular font-normal text-sm text-text-3">{counts[id]}</span>
        </button>
      ))}
    </div>
  );
}

interface DownloadsToolbarProps extends TabsProps {
  /** The Категорії button + menu (before Розклад). */
  categories: ReactNode;
  /** The search field (last, after Категорії and Розклад). */
  search: ReactNode;
}

/** Downloads toolbar (DES-2, DES-4): tabs · spacer · Категорії · Розклад · search; never wraps. */
export function DownloadsToolbar({ categories, search, ...tabs }: DownloadsToolbarProps) {
  return (
    <>
      <Tabs {...tabs} />
      <span className="flex-1" />
      {categories}
      <ScheduleButton />
      {search}
    </>
  );
}

/** One row for the toolbar and the bulk bar, so the select-all box keeps its place (and focus) between them. */
export function ToolbarFrame({ id, children }: { id: string; children: ReactNode }) {
  return (
    <div
      id={id}
      className="flex min-h-[52px] min-w-0 flex-nowrap items-center gap-2 border-line border-b px-4 pt-2"
    >
      {children}
    </div>
  );
}
