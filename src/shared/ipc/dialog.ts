import { open } from "@tauri-apps/plugin-dialog";
import { isTauri } from "./backend";
import { toAppError } from "./errors";

const TORRENT_FILTER = { name: "Torrent", extensions: ["torrent"] };
const EXE_FILTER = { name: "App", extensions: ["exe"] };

type PickOptions = { directory?: boolean; defaultPath?: string; filters?: (typeof TORRENT_FILTER)[] };

/** Native picker, or null in the browser preview (no Tauri). Rejects only with an `AppError`, like `invoke`. */
async function pick(options: PickOptions): Promise<string | null> {
  if (!isTauri()) return null;
  try {
    const picked = await open({ ...options, multiple: false });
    return typeof picked === "string" ? picked : null;
  } catch (err) {
    throw toAppError(err);
  }
}

/** Windows folder picker; cancel → null. */
export const pickFolder = (defaultPath?: string): Promise<string | null> =>
  pick({ directory: true, defaultPath });

/** One `.torrent` file; cancel → null. */
export const pickTorrent = (): Promise<string | null> => pick({ filters: [TORRENT_FILTER] });

/** One `.exe` file (exclusions); cancel → null. */
export const pickExe = (): Promise<string | null> => pick({ filters: [EXE_FILTER] });
