import type {
  DownloadDetails,
  DownloadFocusLive,
  DownloadId,
  DownloadState,
  DownloadSummary,
} from "@contracts";
import { useEffect, useState } from "react";
import { invoke } from "@/shared/ipc";
import { useFocusLive } from "@/shared/store";

type DetailsLoad =
  | { status: "loading" }
  | { status: "error" }
  /** `forState`: the download state the details were fetched for. */
  | { status: "ready"; details: DownloadDetails; forState: DownloadState };

const LOADING: DetailsLoad = { status: "loading" };

/**
 * Static drawer data; `retry` repeats only this request (the download is unaffected). HTTP items refetch on every
 * state change (saved ranges, contract v4.1) and keep the old details meanwhile, also when that refetch fails.
 */
export function useDownloadDetails({ id, kind, state }: DownloadSummary) {
  const [attempt, setAttempt] = useState(0);
  const [load, setLoad] = useState<DetailsLoad>(LOADING);
  const refetchKey = kind === "http" ? state : null;

  // biome-ignore lint/correctness/useExhaustiveDependencies: `attempt` and `refetchKey` only re-run the request.
  useEffect(() => {
    let current = true;
    invoke("download_details", { id }).then(
      (details) => current && setLoad({ status: "ready", details, forState: state }),
      () => current && setLoad((prev) => (prev.status === "ready" ? prev : { status: "error" })),
    );
    return () => {
      current = false;
    };
  }, [id, attempt, refetchKey]);

  const retry = () => {
    setLoad(LOADING);
    setAttempt((n) => n + 1);
  };
  return { load, retry };
}

/** While mounted, `stats:tick` carries this item's live drawer data; cleared on close, removal or page switch. */
export function useFocusSubscription(id: DownloadId): void {
  useEffect(() => {
    // A failed focus only means no live segment/peer numbers; the drawer still shows the summary.
    invoke("download_focus", { id }).catch(() => undefined);
    return () => {
      invoke("download_focus", { id: null }).catch(() => undefined);
    };
  }, [id]);
}

/** Live drawer data for `id` only; the tick may still carry another item's focus for a moment. */
export function useItemFocus(id: DownloadId): DownloadFocusLive | null {
  const focus = useFocusLive();
  return focus?.id === id ? focus : null;
}
