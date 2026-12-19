import type { Session, SessionState } from "@contracts";
import { useEffect, useState } from "react";
import { type MessageKey, useT } from "@/shared/i18n";
import { formatEta } from "@/shared/lib/format";
import { isBackupStandby } from "@/shared/lib/standby";
import { useAppStore, useChannels, useSession } from "@/shared/store";

const RUNNING: ReadonlySet<SessionState> = new Set<SessionState>(["active", "paused"]);
const MS_PER_SEC = 1000;
const TICK_MS = 30_000;

/*
 * The contract has no session start time, so the duration counts from when this window first saw the
 * session running (the app restores the session at launch, so that is close to the real start).
 */
let runningSince: number | null = null;
function track(state: SessionState | undefined): void {
  if (state && RUNNING.has(state)) runningSince ??= Date.now();
  else runningSince = null;
}
track(useAppStore.getState().session?.state);
useAppStore.subscribe((s) => track(s.session?.state));

function useNow(intervalMs: number): number {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), intervalMs);
    return () => window.clearInterval(timer);
  }, [intervalMs]);
  return now;
}

function runningKey(session: Session): MessageKey {
  if (session.mode === "appOnly") return "overview.sub.appOnly";
  return session.balancing === "compatible" ? "overview.sub.systemCompatible" : "overview.sub.systemMax";
}

/** Fixed lines in the same precedence as the pill and the session panel; null = the running line with a duration. */
function fixedKey(session: Session | null, standby: boolean): MessageKey | null {
  if (!session || !RUNNING.has(session.state)) return "overview.sub.off";
  if (session.usingBackup) return "overview.sub.usingBackup";
  if (standby) return "overview.sub.standby";
  return session.state === "paused" ? "overview.sub.paused" : null;
}

/** One-line status under the Огляд title: how long and how combining runs, or that it is off / paused. */
export function OverviewSub() {
  const { t, lang } = useT();
  const session = useSession();
  const channels = useChannels();
  const now = useNow(TICK_MS);
  const fixed = fixedKey(session, isBackupStandby(session, channels));
  if (fixed || !session) return t(fixed ?? "overview.sub.off");
  const seconds = Math.max(0, (now - (runningSince ?? now)) / MS_PER_SEC);
  return t(runningKey(session), { duration: formatEta(seconds, lang) });
}
