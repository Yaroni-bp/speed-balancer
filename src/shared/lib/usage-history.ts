import type { UsageHistory } from "@contracts";

/** The contract's empty form of a range (FR-067: the page right after a clear): no channels, no totals, empty buckets. */
export function blankHistory(history: UsageHistory): UsageHistory {
  return {
    ...history,
    channels: [],
    totals: [],
    buckets: history.buckets.map((b) => ({ ...b, values: [] })),
  };
}
