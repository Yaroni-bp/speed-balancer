import type { CommandName, Commands, StatsRange, UsageHistory } from "@contracts";
import { getBackend } from "./backend";
import { toAppError } from "./errors";

type ReqArgs<C extends CommandName> = Commands[C]["req"] extends void ? [] : [req: Commands[C]["req"]];

/** Typed Tauri command call. Rejects only with an `AppError` (unknown failures become `internal`). */
export async function invoke<C extends CommandName>(
  cmd: C,
  ...args: ReqArgs<C>
): Promise<Commands[C]["res"]> {
  const backend = await getBackend();
  try {
    return (await backend.invoke(cmd, args[0])) as Commands[C]["res"];
  } catch (err) {
    throw toAppError(err);
  }
}

/** FR-066: usage history for one range (the Statistics page refetches it every 60 s while shown). */
export function statsHistory(range: StatsRange): Promise<UsageHistory> {
  return invoke("stats_history", { range });
}

/** FR-067: deletes the usage history only; data caps are untouched. */
export function statsClear(): Promise<void> {
  return invoke("stats_clear");
}
