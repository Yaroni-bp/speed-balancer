import type { SpeedLimit } from "@contracts";
import { invoke } from "@/shared/ipc";
import { useAppStore } from "@/shared/store";
import type { LimitChange } from "./model";
import { type LimitEditor, useLimitEditor } from "./use-limit-editor";

/**
 * `Settings.speedLimit` editor (FR-053). Off still sends the stored `bytesPerSec`: the contract checks it even
 * while disabled, so a draft is never written together with `enabled: false`.
 */
export function useGlobalLimit(limit: SpeedLimit): LimitEditor {
  const setSettings = useAppStore((s) => s.setSettings);
  const send = async (change: LimitChange) => {
    const speedLimit = change.enabled ? change : { enabled: false, bytesPerSec: limit.bytesPerSec };
    setSettings(await invoke("settings_update", { speedLimit }));
  };
  return useLimitEditor(limit, send);
}
