import { getCurrentWindow } from "@tauri-apps/api/window";
import { isTauri } from "./backend";

// Custom title bar actions. In the browser preview there is no native window, so they do nothing.
function withWindow(action: (win: ReturnType<typeof getCurrentWindow>) => Promise<void>): Promise<void> {
  return isTauri() ? action(getCurrentWindow()) : Promise.resolve();
}

export const windowControls = {
  minimize: () => withWindow((w) => w.minimize()),
  toggleMaximize: () => withWindow((w) => w.toggleMaximize()),
  /** Close hides to the tray; downloads and the session keep running. */
  hideToTray: () => withWindow((w) => w.hide()),
};
