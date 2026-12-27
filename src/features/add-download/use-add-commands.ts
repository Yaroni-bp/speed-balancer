import type {
  AppError,
  DownloadAddReq,
  HandoffId,
  LinkProbeResult,
  TorrentMeta,
  TorrentSource,
} from "@contracts";
import { useCallback, useEffect, useRef, useState } from "react";
import { invoke, toAppError } from "@/shared/ipc";
import { useAppStore } from "@/shared/store";

export type Probe =
  | { status: "idle" }
  | { status: "probing"; url: string }
  | { status: "ok"; url: string; result: LinkProbeResult }
  | { status: "error"; url: string; error: AppError };

/**
 * `link_probe` with a stale guard: a re-probe, an edit or closing the dialog drops the older answer.
 * Resolves with the result (null on error or when superseded) so a caller can chain Start on it.
 */
export function useLinkProbe() {
  const [probe, setProbe] = useState<Probe>({ status: "idle" });
  const seq = useRef(0);
  const run = useCallback(async (url: string, handoffId?: HandoffId): Promise<LinkProbeResult | null> => {
    const id = ++seq.current;
    setProbe({ status: "probing", url });
    try {
      const result = await invoke("link_probe", handoffId ? { url, handoffId } : { url });
      if (id !== seq.current) return null;
      setProbe({ status: "ok", url, result });
      return result;
    } catch (err) {
      if (id === seq.current) setProbe({ status: "error", url, error: toAppError(err) });
      return null;
    }
  }, []);
  const reset = useCallback(() => {
    seq.current++;
    setProbe({ status: "idle" });
  }, []);
  useEffect(
    () => () => {
      seq.current++;
    },
    [],
  );
  return { probe, run, reset };
}

type Inspect =
  | { status: "fetching" }
  | { status: "ok"; meta: TorrentMeta }
  | { status: "error"; error: AppError };

/** `torrent_inspect` from mount; leaving while it runs (Cancel, ×, Esc) sends `torrent_inspect_cancel`. */
export function useTorrentInspect(source: TorrentSource): Inspect {
  const [state, setState] = useState<Inspect>({ status: "fetching" });
  useEffect(() => {
    const inspectId = crypto.randomUUID();
    let live = true;
    let pending = true;
    invoke("torrent_inspect", { inspectId, source }).then(
      (meta) => {
        pending = false;
        if (live) setState({ status: "ok", meta });
      },
      (err) => {
        pending = false;
        const error = toAppError(err);
        // metadata_cancelled is the answer to our own cancel: silent.
        if (live && error.code !== "metadata_cancelled") setState({ status: "error", error });
      },
    );
    return () => {
      live = false;
      if (pending) invoke("torrent_inspect_cancel", { inspectId }).catch(() => undefined);
    };
  }, [source]);
  return state;
}

/** One `download_add` at a time; the new row goes into the list right away, then the dialog closes. */
export function useAddSubmit(onDone: () => void) {
  const upsertDownload = useAppStore((s) => s.upsertDownload);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<AppError | null>(null);
  const submit = async (req: DownloadAddReq) => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      upsertDownload(await invoke("download_add", req));
      onDone();
    } catch (err) {
      setError(toAppError(err));
      setBusy(false);
    }
  };
  const clearError = () => setError(null);
  return { busy, error, clearError, submit };
}

export type AddSubmit = ReturnType<typeof useAddSubmit>;
