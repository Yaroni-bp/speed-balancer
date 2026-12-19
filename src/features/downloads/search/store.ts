import type { CategoryId } from "@contracts";
import { create } from "zustand";

interface SearchState {
  query: string;
  /** Categories menu filter (L09); null = all. */
  category: CategoryId | null;
}

// Module-level and not persisted: text and category survive tab and page switches within the run, not restarts (FR-031).
const useSearchStore = create<SearchState>()(() => ({ query: "", category: null }));

export const useSearchQuery = (): string => useSearchStore((s) => s.query);

export function setSearchQuery(query: string): void {
  useSearchStore.setState({ query });
}

export const useCategoryFilter = (): CategoryId | null => useSearchStore((s) => s.category);

export function setCategoryFilter(category: CategoryId | null): void {
  useSearchStore.setState({ category });
}
