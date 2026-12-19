import type { Channel, ChannelId, DataCap } from "@contracts";
import { useMemo } from "react";
import { create } from "zustand";
import { type CapTone, capUsage } from "@/features/channels/cap-model";
import { type AppState, useAppStore, useChannels } from "@/shared/store";
import { MAX_TOASTS } from "@/shared/ui/toast";

export interface CapWarning {
  id: number;
  /** Epoch ms of the crossing (orders cap toasts among the error alerts). */
  at: number;
  channelName: string;
  /** Live cap of the channel, so the toast text follows the current language and usage. */
  cap: DataCap;
}

interface PendingWarning {
  id: number;
  at: number;
  channelId: ChannelId;
}

const usePending = create<{ pending: PendingWarning[] }>(() => ({ pending: [] }));
let nextId = 1;

type Tones = Map<ChannelId, CapTone | null>;

function tonesOf(channels: readonly Channel[]): Tones {
  return new Map(channels.map((c) => [c.id, c.cap ? capUsage(c.cap).tone : null]));
}

/*
 * A toast only on normal → near/reached. Within a period usage falls back below 90 % only through
 * "Reset now", a raised cap or turning the cap off, so this alone gives "once per period" plus every re-arm.
 */
function crossedIds(prev: Tones, next: Tones): ChannelId[] {
  const crossed: ChannelId[] = [];
  for (const [id, tone] of next) {
    if (prev.get(id) === "normal" && (tone === "near" || tone === "reached")) crossed.push(id);
  }
  return crossed;
}

function applyChannels(prev: Tones, next: Tones): void {
  const at = Date.now();
  const crossed = new Set(crossedIds(prev, next));
  usePending.setState((s) => {
    // A cap turned off or a vanished channel drops its toast; a new crossing replaces the channel's old one.
    const kept = s.pending.filter((w) => next.get(w.channelId) && !crossed.has(w.channelId));
    const added = [...crossed].map((channelId) => ({ id: nextId++, at, channelId }));
    return { pending: [...kept, ...added].slice(-MAX_TOASTS) };
  });
}

// Until bootstrap marks the boot ready, every channel list is the baseline (a channel at ≥ 90 % at startup never toasts).
let tones: Tones = tonesOf(useAppStore.getState().channels);
useAppStore.subscribe((state: AppState, prev: AppState) => {
  if (state.channels === prev.channels) return;
  const next = tonesOf(state.channels);
  if (state.boot.status === "ready") applyChannels(tones, next);
  tones = next;
});

function dismissWarning(id: number): void {
  usePending.setState((s) => ({ pending: s.pending.filter((w) => w.id !== id) }));
}

export function useCapWarnings(): { warnings: CapWarning[]; dismiss: (id: number) => void } {
  const pending = usePending((s) => s.pending);
  const channels = useChannels();
  const warnings = useMemo(() => {
    const byId = new Map(channels.map((c) => [c.id, c]));
    return pending.flatMap((w) => {
      const channel = byId.get(w.channelId);
      return channel?.cap ? [{ id: w.id, at: w.at, channelName: channel.name, cap: channel.cap }] : [];
    });
  }, [pending, channels]);
  return { warnings, dismiss: dismissWarning };
}
