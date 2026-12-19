import type { CategoryId, DownloadSummary } from "@contracts";
import { countByTab, type DownloadTab, inTab } from "../model";

// Ukrainian rules on both sides, so "Ї"/"ї" and Latin letters fold the same way (FR-031).
const SEARCH_LOCALE = "uk";

export const normalizeQuery = (query: string): string => query.trim().toLocaleLowerCase(SEARCH_LOCALE);

/** Substring of the name for an already normalized needle; an empty needle matches everything. */
export const nameMatches = (d: DownloadSummary, needle: string): boolean =>
  !needle || d.name.toLocaleLowerCase(SEARCH_LOCALE).includes(needle);

interface ListFilter {
  tab: DownloadTab;
  query: string;
  /** null = all categories. */
  category: CategoryId | null;
}

interface FilteredDownloads {
  /** Rows of the current tab that match the search and the category. */
  items: DownloadSummary[];
  /** Per-tab counts of the search + category matches, so the tabs show where the hits are. */
  counts: Record<DownloadTab, number>;
}

/** Search and category combined with the tab; one pass for the matches, one for the tab. */
export function filterDownloads(
  downloads: readonly DownloadSummary[],
  { tab, query, category }: ListFilter,
): FilteredDownloads {
  const needle = normalizeQuery(query);
  const matches = downloads.filter(
    (d) => (category === null || d.category === category) && nameMatches(d, needle),
  );
  return { items: matches.filter((d) => inTab(tab, d)), counts: countByTab(matches) };
}
