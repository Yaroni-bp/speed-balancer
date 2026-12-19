import type { AppError, StatsRange, UsageHistory } from "@contracts";
import { useCallback, useEffect, useRef, useState } from "react";
import { statsHistory, toAppError } from "@/shared/ipc";
import { blankHistory } from "@/shared/lib/usage-history";

/** The core samples the ledger every 60 s, so a faster refetch would only repeat the same numbers. */
const REFRESH_MS = 60_000;

interface StatsHistoryState {
  data: UsageHistory | null;
  /** No data for the requested range yet (first load or a range switch) → skeleton. */
  loading: boolean;
  /** Set only while there's nothing to show; a failed background refetch keeps the shown data. */
  error: AppError | null;
  retry: () => void;
  /** After a successful `stats_clear`: show the empty form at once and drop any refetch still in flight. */
  cleared: () => void;
}

/** `stats_history` for one range: fetched on mount and on every range change, refetched every 60 s while mounted. */
export function useStatsHistory(range: StatsRange): StatsHistoryState {
  const [data, setData] = useState<UsageHistory | null>(null);
  // Tagged with its range so a range switch never shows the previous range's failure.
  const [failure, setFailure] = useState<{ range: StatsRange; error: AppError } | null>(null);
  const requestId = useRef(0);

  const load = useCallback(async () => {
    const id = ++requestId.current;
    try {
      const history = await statsHistory(range);
      if (id !== requestId.current) return;
      setData(history);
      setFailure(null);
    } catch (err) {
      if (id === requestId.current) setFailure({ range, error: toAppError(err) });
    }
  }, [range]);

  useEffect(() => {
    void load();
    const timer = window.setInterval(() => void load(), REFRESH_MS);
    return () => window.clearInterval(timer);
  }, [load]);

  const retry = useCallback(() => {
    setFailure(null);
    void load();
  }, [load]);

  const cleared = useCallback(() => {
    requestId.current++;
    setData((prev) => (prev ? blankHistory(prev) : prev));
  }, []);

  const current = data?.range === range ? data : null;
  const error = current === null && failure?.range === range ? failure.error : null;
  return { data: current, loading: current === null && error === null, error, retry, cleared };
}
