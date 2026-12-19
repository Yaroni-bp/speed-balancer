import type { Channel, Session } from "@contracts";

/** A backup the session keeps in reserve: running, selected, but not among the channels getting new work. */
export function isStandbyChannel(channel: Channel, session: Session | null): boolean {
  if (!session || channel.role !== "backup" || !channel.selected) return false;
  const running = session.state === "active" || session.state === "paused";
  return running && !session.activeChannelIds.includes(channel.id);
}

/**
 * Healthy selected backups waiting while a System-wide session runs on one main channel (FR-019 CR-2).
 * Empty for any other session, so a plain `paused` keeps its warn state.
 */
export function waitingBackups(session: Session | null, channels: readonly Channel[]): Channel[] {
  if (session?.mode !== "systemWide" || session.state !== "paused" || session.usingBackup) return [];
  return channels.filter(
    (c) => c.role === "backup" && c.selected && c.health === "ok" && !session.activeChannelIds.includes(c.id),
  );
}

/** Paused by design, not by failure: shown as a calm "backup on standby" (DESIGN iter-3 "Резерв напоготові"). */
export function isBackupStandby(session: Session | null, channels: readonly Channel[]): boolean {
  return waitingBackups(session, channels).length > 0;
}
