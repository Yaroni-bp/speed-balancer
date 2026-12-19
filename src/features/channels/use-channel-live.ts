import type { ChannelId, ChannelShare } from "@contracts";
import { useMemo } from "react";
import { useLive } from "@/shared/store";

/** Latest per-channel throughput from `stats:tick`, by channel id (empty before the first tick). */
export function useChannelLive(): ReadonlyMap<ChannelId, ChannelShare> {
  const live = useLive();
  return useMemo(() => new Map((live?.channels ?? []).map((c) => [c.id, c])), [live]);
}
