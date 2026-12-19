import type { Channel } from "@contracts";
import type { StateCreator } from "zustand";
import type { AppState } from "./types";

export interface ChannelsSlice {
  channels: Channel[];
  setChannels: (channels: Channel[]) => void;
  /** Applies one channel returned by `channel_select`. */
  upsertChannel: (channel: Channel) => void;
}

export const createChannelsSlice: StateCreator<AppState, [], [], ChannelsSlice> = (set) => ({
  channels: [],
  setChannels: (channels) => set({ channels }),
  upsertChannel: (channel) =>
    set((s) => ({ channels: s.channels.map((c) => (c.id === channel.id ? channel : c)) })),
});
