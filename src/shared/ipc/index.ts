import { isTauri } from "./backend";

export type { Unlisten } from "./backend";
export { invoke, statsClear, statsHistory } from "./client";
export { pickExe, pickFolder, pickTorrent } from "./dialog";
export { type FileDrag, onFileDrag } from "./drag-drop";
export { INTERNAL_ERROR, isAppError, toAppError } from "./errors";
export { listen } from "./events";
export { windowControls } from "./window";

/** True in the Vite browser preview (no Tauri core): data comes from contracts/fixtures. */
export function isPreview(): boolean {
  return import.meta.env.DEV && !isTauri();
}
