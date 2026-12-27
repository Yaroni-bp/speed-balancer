import { create } from "zustand";
import { createBootSlice } from "./boot";
import { createChannelsSlice } from "./channels";
import { createDownloadsSlice } from "./downloads";
import { createIntegrationsSlice } from "./integrations";
import { createLiveSlice } from "./live";
import { createNoticesSlice } from "./notices";
import { createSessionSlice } from "./session";
import { createSettingsSlice, selectLanguage } from "./settings";
import type { AppState } from "./types";

/** Single app store, fed only by `app_bootstrap`, the core events and command results (./sync.ts). */
export const useAppStore = create<AppState>()((...a) => ({
  ...createBootSlice(...a),
  ...createSettingsSlice(...a),
  ...createChannelsSlice(...a),
  ...createSessionSlice(...a),
  ...createDownloadsSlice(...a),
  ...createLiveSlice(...a),
  ...createNoticesSlice(...a),
  ...createIntegrationsSlice(...a),
}));

export type { BootStatus } from "./boot";
export type { Alert } from "./notices";
export type { AppState };
export { selectLanguage };

export const useBoot = () => useAppStore((s) => s.boot);
export const useSettings = () => useAppStore((s) => s.settings);
export const useChannels = () => useAppStore((s) => s.channels);
export const useSession = () => useAppStore((s) => s.session);
export const useDownloads = () => useAppStore((s) => s.downloads);
export const useLive = () => useAppStore((s) => s.live);
export const useNotices = () => useAppStore((s) => s.notices);
/** A crashed session left the network changed and only "Відновити мережу" undoes it. */
export const useRestoreNeeded = () =>
  useAppStore((s) => s.notices.some((n) => n.code === "networkRestoreNeeded"));
export const useAlerts = () => useAppStore((s) => s.alerts);
export const useScheduleStatus = () => useAppStore((s) => s.scheduleStatus);
export const useAutostart = () => useAppStore((s) => s.autostart);
export const useBrowserStatus = () => useAppStore((s) => s.browser);
export const useTorrentIncoming = () => useAppStore((s) => s.torrentIncoming);
export const useHandoffs = () => useAppStore((s) => s.handoffs);
/** Live drawer data for the focused item; null without a focus or before its first tick. */
export const useFocusLive = () => useAppStore((s) => s.live?.focus ?? null);
