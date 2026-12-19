import type { CategoryId, DownloadSummary } from "@contracts";
import { Download, Plus, SearchX } from "lucide-react";
import { useId, useMemo, useState } from "react";
import { flushSync } from "react-dom";
import { AddButton } from "@/features/add-download/AddButton";
import { openAddDialog } from "@/features/add-download/store";
import { CategoryEmpty } from "@/features/categories/CategoryEmpty";
import { CategoryMenu } from "@/features/categories/CategoryMenu";
import { categoryCounts } from "@/features/categories/category-model";
import { DetailsHost } from "@/features/download-details/DetailsDrawer";
import { Page, PageHeader } from "@/shared/components/Page";
import { useT } from "@/shared/i18n";
import { useDownloads, useSettings } from "@/shared/store";
import { Button } from "@/shared/ui/button";
import { EmptyState } from "@/shared/ui/empty-state";
import { Kbd } from "@/shared/ui/kbd";
import { BulkBar } from "./bulk/BulkBar";
import { BulkRemoveDialog } from "./bulk/BulkRemoveDialog";
import { SelectAllBox } from "./bulk/SelectAllBox";
import { type Selection, useSelection } from "./bulk/selection";
import { useBulkFlow } from "./bulk/use-bulk-flow";
import { DownloadList } from "./DownloadList";
import { DownloadsToolbar, ToolbarFrame, tabId } from "./DownloadsToolbar";
import type { DownloadTab } from "./model";
import { RemoveDialog } from "./RemoveDialog";
import { filterDownloads, normalizeQuery } from "./search/filter";
import { SearchEmpty } from "./search/SearchEmpty";
import { SearchField } from "./search/SearchField";
import { setCategoryFilter, setSearchQuery, useCategoryFilter, useSearchQuery } from "./search/store";
import { type RowEnv, useRowEnv } from "./use-download-actions";
import { usePageKeys } from "./use-page-keys";

/** First run (critique iter-1 upgrade 5): secondary Add with its shortcut + the drag-and-drop route. */
function FirstRunEmpty() {
  const { t } = useT();
  const action = (
    <div className="flex flex-col items-start gap-2">
      <Button aria-keyshortcuts="Control+V" onClick={() => openAddDialog()}>
        <Plus aria-hidden strokeWidth={1.6} />
        {t("action.addDownload")}
        <Kbd>{t("action.addDownload.kbd")}</Kbd>
      </Button>
      <p className="m-0 text-sm text-text-3">{t("downloads.empty.drop")}</p>
    </div>
  );
  return (
    <EmptyState icon={Download} title={t("downloads.empty.title")} action={action}>
      {t("downloads.empty.body")}
    </EmptyState>
  );
}

interface EmptyProps {
  /** Matches (search + category) across every tab. */
  matchesAll: number;
  tab: DownloadTab;
  query: string;
  category: CategoryId | null;
  onShowAll: () => void;
  onResetSearch: () => void;
  onAllCategories: () => void;
}

/** No rows for the current filters: the category wins (it names both filters), then search, then the tab. */
function FilterEmpty({ matchesAll, tab, query, category, ...on }: EmptyProps) {
  const { t } = useT();
  if (category) {
    return (
      <CategoryEmpty
        category={category}
        tab={tab}
        query={query}
        matchesAll={matchesAll}
        onShowAllCategories={on.onAllCategories}
        onShowAllTabs={on.onShowAll}
        onResetSearch={on.onResetSearch}
      />
    );
  }
  if (normalizeQuery(query)) {
    return (
      <SearchEmpty
        query={query}
        tab={tab}
        matchesAll={matchesAll}
        onReset={on.onResetSearch}
        onShowAll={on.onShowAll}
      />
    );
  }
  const showAll = (
    <Button size="sm" onClick={on.onShowAll}>
      {t("downloads.all")}
    </Button>
  );
  return <EmptyState icon={SearchX} title={t("downloads.filterEmpty.title")} action={showAll} />;
}

interface BodyProps extends EmptyProps {
  all: number;
  items: readonly DownloadSummary[];
  env: RowEnv;
  selection: Selection;
}

function ListBody({ all, items, env, selection, ...empty }: BodyProps) {
  const { t } = useT();
  if (all === 0) return <FirstRunEmpty />;
  if (items.length === 0) return <FilterEmpty {...empty} />;
  // Keyed by the filters so the roving focus starts at the top of each list.
  return (
    <DownloadList
      key={`${empty.tab}-${empty.category ?? "all"}`}
      items={items}
      env={env}
      label={t("downloads.title")}
      selected={selection.ids}
      onToggle={selection.toggle}
    />
  );
}

/** Tab + search + category + selection for the list; the selection clears whenever a filter changes. */
function useListView() {
  const downloads = useDownloads();
  const [tab, setTab] = useState<DownloadTab>("all");
  const query = useSearchQuery();
  const category = useCategoryFilter();
  const { items, counts } = useMemo(
    () => filterDownloads(downloads, { tab, query, category }),
    [downloads, tab, query, category],
  );
  const categoryCount = useMemo(() => categoryCounts(downloads, tab, query), [downloads, tab, query]);
  const selection = useSelection(items);
  return {
    all: downloads.length,
    tab,
    query,
    category,
    items,
    counts,
    categoryCount,
    selection,
    changeTab: (next: DownloadTab) => {
      setTab(next);
      selection.clear();
    },
    changeQuery: (next: string) => {
      setSearchQuery(next);
      selection.clear();
    },
    changeCategory: (next: CategoryId | null) => {
      setCategoryFilter(next);
      selection.clear();
    },
  };
}

type ListView = ReturnType<typeof useListView>;

/** Ctrl+F → search (the bulk bar gives way first); Esc → selection, then search text (DESIGN §4). */
function useListKeys(view: ListView, ids: Ids) {
  const clearSelection = () => {
    // The bar's buttons unmount; the select-all box stays, so focus moves there instead of being lost.
    const inBar = document.getElementById(ids.toolbar)?.contains(document.activeElement);
    view.selection.clear();
    if (inBar) document.getElementById(ids.selectAll)?.focus();
  };
  usePageKeys({
    onFind: () => {
      flushSync(view.selection.clear);
      const input = document.getElementById(ids.search) as HTMLInputElement | null;
      input?.focus();
      input?.select();
    },
    onEscape: () => {
      if (view.selection.items.length > 0) clearSelection();
      else if (view.query) view.changeQuery("");
      else return false;
      return true;
    },
  });
  return clearSelection;
}

function ListCategories({ view }: { view: ListView }) {
  return (
    <CategoryMenu
      category={view.category}
      counts={view.categoryCount}
      tab={view.tab}
      query={view.query}
      onChange={view.changeCategory}
    />
  );
}

type Ids = { panel: string; search: string; selectAll: string; toolbar: string };

interface ListToolbarProps {
  base: string;
  ids: Ids;
  view: ListView;
  bulk: ReturnType<typeof useBulkFlow>;
  bulkLabel: string | null;
  onClearSelection: () => void;
}

/** The toolbar, or the bulk bar while rows are selected; the select-all box is shared by both. */
function ListToolbar({ base, ids, view, bulk, bulkLabel, onClearSelection }: ListToolbarProps) {
  return (
    <ToolbarFrame id={ids.toolbar}>
      <SelectAllBox
        id={ids.selectAll}
        selected={view.selection.items.length}
        total={view.items.length}
        onToggle={view.selection.toggleAll}
      />
      {bulkLabel ? (
        <BulkBar
          items={view.selection.items}
          busy={bulk.busy}
          onPause={bulk.pause}
          onResume={bulk.resume}
          onClear={onClearSelection}
          onRemove={() => bulk.askRemove(document.getElementById(ids.selectAll))}
        />
      ) : (
        <DownloadsToolbar
          base={base}
          panelId={ids.panel}
          tab={view.tab}
          counts={view.counts}
          onTab={view.changeTab}
          categories={<ListCategories view={view} />}
          search={<SearchField id={ids.search} query={view.query} onQuery={view.changeQuery} />}
        />
      )}
    </ToolbarFrame>
  );
}

/** Завантаження (DESIGN §4 list page): header · toolbar or bulk bar · windowed rows · drawer · confirms. */
export default function DownloadsPage() {
  const { t } = useT();
  const settings = useSettings();
  const view = useListView();
  const { env, remove } = useRowEnv();
  const bulk = useBulkFlow(view.selection);
  const base = useId();
  const ids: Ids = {
    panel: `${base}-panel`,
    search: `${base}-search`,
    selectAll: `${base}-all`,
    toolbar: `${base}-bar`,
  };
  const clearSelection = useListKeys(view, ids);
  const selected = view.selection.items.length;
  const bulkLabel = selected > 0 ? t("bulk.selected", { n: selected }) : null;
  const sub = settings ? t("downloads.sub", { n: settings.maxActiveDownloads }) : undefined;

  return (
    <Page>
      <PageHeader title={t("downloads.title")} sub={sub} actions={<AddButton />} />
      <section aria-label={t("downloads.title")} className="min-w-0 rounded-lg border border-line bg-surface">
        <ListToolbar
          base={base}
          ids={ids}
          view={view}
          bulk={bulk}
          bulkLabel={bulkLabel}
          onClearSelection={clearSelection}
        />
        <div
          role="tabpanel"
          id={ids.panel}
          // While the bulk bar shows, the tabs are unmounted: label the panel by the page instead.
          aria-labelledby={bulkLabel ? undefined : tabId(base, view.tab)}
          aria-label={bulkLabel ? t("downloads.title") : undefined}
        >
          <ListBody
            all={view.all}
            items={view.items}
            matchesAll={view.counts.all}
            tab={view.tab}
            query={view.query}
            category={view.category}
            env={env}
            selection={view.selection}
            onShowAll={() => view.changeTab("all")}
            onResetSearch={() => view.changeQuery("")}
            onAllCategories={() => view.changeCategory(null)}
          />
        </div>
      </section>
      <RemoveDialog request={remove.request} onClose={remove.close} />
      <BulkRemoveDialog request={bulk.removeRequest} onClose={bulk.closeRemove} onDone={bulk.removeDone} />
      <DetailsHost />
    </Page>
  );
}
