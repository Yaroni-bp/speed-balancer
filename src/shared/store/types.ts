import type { BootSlice } from "./boot";
import type { ChannelsSlice } from "./channels";
import type { DownloadsSlice } from "./downloads";
import type { IntegrationsSlice } from "./integrations";
import type { LiveSlice } from "./live";
import type { NoticesSlice } from "./notices";
import type { SessionSlice } from "./session";
import type { SettingsSlice } from "./settings";

export type AppState = BootSlice &
  SettingsSlice &
  ChannelsSlice &
  SessionSlice &
  DownloadsSlice &
  LiveSlice &
  NoticesSlice &
  IntegrationsSlice;
