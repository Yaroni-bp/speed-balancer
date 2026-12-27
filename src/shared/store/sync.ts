import type { Bootstrap, Settings } from "@contracts";
import { invoke, isPreview, listen, toAppError, type Unlisten } from "@/shared/ipc";
import { detectLanguage } from "@/shared/lib/language";
import { useAppStore } from "./index";

// Marks that the OS language was written to settings once (FR-027: OS language on first run only).
const LANGUAGE_INIT_KEY = "sb.languageInitialized";

function applyBootstrap(data: Bootstrap): void {
  const s = useAppStore.getState();
  s.setSettings(data.settings);
  s.setChannels(data.channels);
  s.setSession(data.session);
  s.setDownloads(data.downloads);
  s.setNotices(data.notices);
  s.addIncoming(data.incoming);
  s.setScheduleStatus(data.scheduleStatus);
  s.setAutostart(data.autostart);
  s.setBrowser(data.browser);
  s.setTorrentIncoming(data.torrentIncoming);
  s.setHandoffs(data.handoffs);
  s.setBoot({ status: "ready", error: null, version: data.version });
}

async function syncFirstRunLanguage(settings: Settings): Promise<void> {
  if (localStorage.getItem(LANGUAGE_INIT_KEY)) return;
  const language = detectLanguage();
  const { setSettings, reportError } = useAppStore.getState();
  if (isPreview()) {
    setSettings({ ...settings, language }); // preview has no core to persist it
    return;
  }
  try {
    if (language !== settings.language) setSettings(await invoke("settings_update", { language }));
    localStorage.setItem(LANGUAGE_INIT_KEY, "1");
  } catch (err) {
    reportError(toAppError(err));
  }
}

/** Loads (or reloads after an error) the bootstrap snapshot. */
export async function loadBootstrap(): Promise<void> {
  const { setBoot } = useAppStore.getState();
  setBoot({ status: "loading", error: null, version: null });
  try {
    const data = await invoke("app_bootstrap");
    applyBootstrap(data);
    await syncFirstRunLanguage(data.settings);
  } catch (err) {
    setBoot({ status: "error", error: toAppError(err), version: null });
  }
}

function subscribeAll(): Promise<Unlisten>[] {
  const s = useAppStore.getState();
  return [
    listen("stats:tick", s.setLive),
    listen("channels:changed", s.setChannels),
    listen("session:changed", s.setSession),
    listen("download:changed", s.upsertDownload),
    listen("download:removed", ({ id }) => s.removeDownload(id)),
    listen("settings:changed", s.setSettings),
    listen("app:incoming", (item) => s.addIncoming([item])),
    listen("app:notice", s.addNotice),
    listen("schedule:changed", s.setScheduleStatus),
    listen("browser:changed", s.setBrowser),
    listen("torrentIncoming:changed", s.setTorrentIncoming),
    listen("app:handoff", s.addHandoff),
    listen("app:handoff-expired", ({ id }) => s.removeHandoff(id)),
  ];
}

/** Subscribes to every core event, then loads the snapshot. Returns the teardown. */
export function startSync(): () => void {
  const pending = subscribeAll();
  void loadBootstrap();
  return () => {
    for (const p of pending)
      void p.then(
        (unlisten) => unlisten(),
        () => undefined,
      );
  };
}
