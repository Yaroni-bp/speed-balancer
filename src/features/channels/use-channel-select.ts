import type { Channel, ChannelId } from "@contracts";
import { useCallback, useState } from "react";
import { invoke, toAppError } from "@/shared/ipc";
import { useAppStore } from "@/shared/store";

function without(set: ReadonlySet<ChannelId>, id: ChannelId): ReadonlySet<ChannelId> {
  const next = new Set(set);
  next.delete(id);
  return next;
}

/** Toggles a channel via `channel_select`; the row stays disabled until the core answers (no double toggles). */
export function useChannelSelect() {
  const [pending, setPending] = useState<ReadonlySet<ChannelId>>(() => new Set());
  const upsertChannel = useAppStore((s) => s.upsertChannel);
  const reportError = useAppStore((s) => s.reportError);

  const toggle = useCallback(
    async (channel: Channel) => {
      setPending((p) => new Set(p).add(channel.id));
      try {
        upsertChannel(await invoke("channel_select", { id: channel.id, selected: !channel.selected }));
      } catch (err) {
        reportError(toAppError(err));
      } finally {
        setPending((p) => without(p, channel.id));
      }
    },
    [upsertChannel, reportError],
  );

  return { pending, toggle };
}
