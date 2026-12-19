import { getCurrentWebview } from "@tauri-apps/api/webview";
import { isTauri, type Unlisten } from "./backend";

/** OS file drags over the window. Only Tauri sees file paths; `over` carries none, so it is not forwarded. */
export type FileDrag = { type: "enter" | "drop"; paths: string[] } | { type: "leave" };

/** Subscribes to native file drag-and-drop. In the browser preview there are no paths, so nothing fires. */
export async function onFileDrag(cb: (drag: FileDrag) => void): Promise<Unlisten> {
  if (!isTauri()) return () => undefined;
  return getCurrentWebview().onDragDropEvent(({ payload }) => {
    if (payload.type === "over") return;
    cb(payload.type === "leave" ? { type: "leave" } : { type: payload.type, paths: payload.paths });
  });
}
