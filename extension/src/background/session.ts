// Read-modify-write of storage.session, serialized: concurrent handoffs and pings must not drop each other's updates.
import { type ItemResult, type RecentItem, readSession, type SessionState } from "../shared/state.js";

const RECENT_MAX = 5;
const BYPASS_TTL_MS = 60_000;

let queue: Promise<unknown> = Promise.resolve();

export function updateSession(change: (state: SessionState) => Partial<SessionState>): Promise<void> {
  const run = queue.then(async () => {
    await chrome.storage.session.set(change(await readSession()));
  });
  queue = run.catch(() => undefined);
  return run;
}

export function putRecent(item: RecentItem): Promise<void> {
  return updateSession((s) => ({
    recent: [item, ...s.recent.filter((i) => i.id !== item.id)].slice(0, RECENT_MAX),
  }));
}

export function withResult(recent: RecentItem[], id: string, result: ItemResult): RecentItem[] {
  return recent.map((item) => (item.id === id ? { ...item, result } : item));
}

export function isBypassed(bypass: Record<string, number>, url: string, now: number): boolean {
  return (bypass[url] ?? 0) > now;
}

/** Adds the URL for 60 s and drops expired entries, so the set never grows past a minute of fallbacks. */
export function addBypass(url: string): Promise<void> {
  return updateSession((s) => {
    const now = Date.now();
    const live = Object.entries(s.bypass).filter(([, expires]) => expires > now);
    return { bypass: { ...Object.fromEntries(live), [url]: now + BYPASS_TTL_MS } };
  });
}
