import { pickTorrent } from "@/shared/ipc";
import { runPicker } from "@/shared/lib/run-picker";
import { torrentFileRequest } from "./model";
import { useAddDialog } from "./store";

/** Header "Відкрити .torrent": the picked file opens the torrent dialog (queued if one is open). */
export const openTorrentFile = (): void =>
  void runPicker(pickTorrent, (path) => useAddDialog.getState().open(torrentFileRequest(path)));

/** "Обрати інший файл…" after invalid_torrent: swaps the request in place, never a modal on a modal. */
export const replaceTorrentFile = (): void =>
  void runPicker(pickTorrent, (path) => useAddDialog.getState().replace(torrentFileRequest(path)));
