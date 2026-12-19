import type { DownloadDetails, DownloadFocusLive, DownloadId } from "@contracts";
import { useEffect, useState } from "react";
import { invoke } from "@/shared/ipc";
import { useFocusLive } from "@/shared/store";

type DetailsLoad =
  | { status: "loading" }
  | { status: "error" }
  | { status: "ready"; details: DownloadDetails };

/** Static drawer data, fetched once per open; `retry` repeats only this request (the download is unaffected). */
export function useDownloadDetails(id: DownloadId) {
  const [attempt, setAttempt] = useState(0);
  const [load, setLoad] = useState<DetailsLoad>({ status: "loading" });

  // biome-ignore lint/correctness/useExhaustiveDependencies: `attempt` re-runs the request on Retry.
  useEffect(() => {
    let current = true;
    setLoad({ status: "loading" });
    invoke("download_details", { id }).then(
      (details) => current && setLoad({ status: "ready", details }),
      () => current && setLoad({ status: "error" }),
    );
    return () => {
      current = false;
    };
  }, [id, attempt]);

  return { load, retry: () => setAttempt((n) => n + 1) };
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
