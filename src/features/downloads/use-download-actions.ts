import type { ChannelId, DownloadId, DownloadLive, DownloadOpenReq, DownloadSummary } from "@contracts";
import { useMemo, useState } from "react";
import { invoke, toAppError } from "@/shared/ipc";
import { channelColour } from "@/shared/lib/channel-color";
import { useAppStore, useChannels, useLive } from "@/shared/store";
import { useRemoveConfirm } from "./RemoveDialog";
import type { ChannelInfo } from "./RowMeta";

type StateCommand =
  | "download_pause"
  | "download_resume"
  | "download_retry"
  | "torrent_seed_start"
  | "torrent_seed_stop"
  | "download_start_now";

export interface DownloadActions {
  /** Ids with a command in flight: their buttons are disabled (no double submit). */
  pending: ReadonlySet<DownloadId>;
  pause: (id: DownloadId) => void;
  resume: (id: DownloadId) => void;
  retry: (id: DownloadId) => void;
  seedStart: (id: DownloadId) => void;
  seedStop: (id: DownloadId) => void;
  /** "Почати зараз": runs a waiting/queued item now, ignoring the schedule (FR-045). */
  startNow: (id: DownloadId) => void;
  open: (id: DownloadId, target: DownloadOpenReq["target"]) => void;
}

/** Row commands: the returned summary goes straight into the store; failures go to the alert stack. */
export function useDownloadActions(): DownloadActions {
  const upsert = useAppStore((s) => s.upsertDownload);
  const reportError = useAppStore((s) => s.reportError);
  const [pending, setPending] = useState<ReadonlySet<DownloadId>>(new Set());

  return useMemo(() => {
    const mark = (id: DownloadId, on: boolean) =>
      setPending((prev) => {
        const next = new Set(prev);
        if (on) next.add(id);
        else next.delete(id);
        return next;
      });
    const run = async (id: DownloadId, call: () => Promise<unknown>) => {
      mark(id, true);
      try {
        await call();
      } catch (err) {
        reportError(toAppError(err));
      } finally {
        mark(id, false);
      }
    };
    const change = (cmd: StateCommand) => (id: DownloadId) =>
      void run(id, async () => upsert(await invoke(cmd, { id })));
    return {
      pending,
      pause: change("download_pause"),
      resume: change("download_resume"),
      retry: change("download_retry"),
      seedStart: change("torrent_seed_start"),
      seedStop: change("torrent_seed_stop"),
      startNow: change("download_start_now"),
      open: (id, target) => void run(id, () => invoke("download_open", { id, target })),
    };
  }, [pending, upsert, reportError]);
}

/** Everything a row host passes down besides the item itself. */
export interface RowEnv {
  live: ReadonlyMap<DownloadId, DownloadLive>;
  channels: ReadonlyMap<ChannelId, ChannelInfo>;
  actions: DownloadActions;
  onRemove: (d: DownloadSummary, returnTo: HTMLElement | null) => void;
}

/** Row data + commands + the remove confirm, for a list host (Завантаження page, Огляд block). */
export function useRowEnv() {
  const live = useDownloadLive();
  const channels = useChannelInfo();
  const actions = useDownloadActions();
  const remove = useRemoveConfirm();
  const env: RowEnv = { live, channels, actions, onRemove: remove.ask };
  return { env, remove };
}

/** Channel name + data colour by id, for meta shares and progress segments. */
export function useChannelInfo(): ReadonlyMap<ChannelId, ChannelInfo> {
  const channels = useChannels();
  return useMemo(
    () => new Map(channels.map((c) => [c.id, { name: c.name, colour: channelColour(c.colorIndex) }])),
    [channels],
  );
}

/** Latest live numbers per download (only downloading/seeding items are in a tick). */
export function useDownloadLive(): ReadonlyMap<DownloadId, DownloadLive> {
  const live = useLive();
  return useMemo(() => new Map((live?.downloads ?? []).map((d) => [d.id, d])), [live]);
}
