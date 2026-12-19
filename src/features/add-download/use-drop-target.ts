import { useEffect, useState } from "react";
import { type FileDrag, onFileDrag } from "@/shared/ipc";
import { isTorrentPath, requestForText, torrentFileRequest } from "./model";
import { useAddDialog } from "./store";

export type DropState = "accept" | "reject" | null;

const LINK_TYPES = ["text/uri-list", "text/plain"];

/** A dragged link (not a file): files only come with paths through the native drag events. */
function isLinkDrag(e: DragEvent): boolean {
  const types = e.dataTransfer?.types ?? [];
  return !types.includes("Files") && LINK_TYPES.some((t) => types.includes(t));
}

function droppedLink(data: DataTransfer | null): string {
  const uri = data?.getData("text/uri-list") ?? "";
  const first = uri.split(/\r?\n/).find((line) => line.trim() !== "" && !line.startsWith("#"));
  return first ?? data?.getData("text/plain") ?? "";
}

const dialogOpen = () => useAddDialog.getState().current !== null;

/** Native `.torrent` drops (Tauri gives paths): accept outline for torrents, reject outline for other files. */
function useFileDrops(enabled: boolean, setState: (s: DropState) => void): void {
  useEffect(() => {
    if (!enabled) return;
    const onDrag = (drag: FileDrag) => {
      if (drag.type === "leave" || dialogOpen()) return setState(null);
      const torrents = drag.paths.filter(isTorrentPath);
      if (drag.type === "enter") return setState(torrents.length > 0 ? "accept" : "reject");
      setState(null);
      const { open } = useAddDialog.getState();
      for (const path of torrents) open(torrentFileRequest(path));
    };
    const pending = onFileDrag(onDrag);
    return () =>
      void pending.then(
        (unlisten) => unlisten(),
        () => undefined,
      );
  }, [enabled, setState]);
}

/** HTML5 link drags from a browser; file drags are only kept from navigating the webview away. */
function useLinkDrops(enabled: boolean, setState: (s: DropState) => void): void {
  useEffect(() => {
    if (!enabled) return;
    const onOver = (e: DragEvent) => {
      e.preventDefault();
      const link = isLinkDrag(e) && !dialogOpen();
      if (e.dataTransfer) e.dataTransfer.dropEffect = link ? "copy" : "none";
      if (link) setState("accept");
    };
    const onLeave = (e: DragEvent) => {
      if (e.relatedTarget === null) setState(null);
    };
    const onDrop = (e: DragEvent) => {
      e.preventDefault();
      setState(null);
      if (!isLinkDrag(e) || dialogOpen()) return;
      useAddDialog.getState().open(requestForText(droppedLink(e.dataTransfer)));
    };
    window.addEventListener("dragover", onOver);
    window.addEventListener("dragleave", onLeave);
    window.addEventListener("drop", onDrop);
    return () => {
      window.removeEventListener("dragover", onOver);
      window.removeEventListener("dragleave", onLeave);
      window.removeEventListener("drop", onDrop);
    };
  }, [enabled, setState]);
}

/** Drop target state for the whole window below the title bar. */
export function useDropTarget(enabled: boolean): DropState {
  const [state, setState] = useState<DropState>(null);
  useFileDrops(enabled, setState);
  useLinkDrops(enabled, setState);
  return state;
}
