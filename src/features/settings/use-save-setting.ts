import type { SettingsUpdateReq } from "@contracts";
import { invoke } from "@/shared/ipc";
import { type SaveState, useSaveCommand } from "@/shared/lib/use-save-command";
import { useAppStore } from "@/shared/store";

/** One row's `settings_update`. */
export function useSaveSetting(): SaveState<SettingsUpdateReq> {
  const setSettings = useAppStore((s) => s.setSettings);
  return useSaveCommand(async (patch: SettingsUpdateReq) =>
    setSettings(await invoke("settings_update", patch)),
  );
}
