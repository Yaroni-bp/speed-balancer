import type { AppError, ChannelId, DownloadLive, DownloadState, DownloadSummary } from "@contracts";
import { type Language, localeOf, type MessageKey, translate } from "@/shared/i18n";
import { bytesValueIn, formatBytes } from "@/shared/lib/format";

export type DownloadTab = "all" | "active" | "completed" | "errors";
export const TABS: readonly DownloadTab[] = ["all", "active", "completed", "errors"];

export const TAB_LABEL: Record<DownloadTab, MessageKey> = {
  all: "tab.all",
  active: "tab.active",
  completed: "tab.completed",
  errors: "tab.errors",
};

// Buckets from the T002 frame (11 / 8 / 2 / 1): seeding counts as completed.
// Waiting sits with queued; checking stays active until it turns into seeding or completed.
const TAB_OF: Record<DownloadState, Exclude<DownloadTab, "all">> = {
  queued: "active",
  probing: "active",
  downloading: "active",
  paused: "active",
  waiting: "active",
  checking: "active",
  completed: "completed",
  seeding: "completed",
  error: "errors",
};

export const inTab = (tab: DownloadTab, d: DownloadSummary): boolean =>
  tab === "all" || TAB_OF[d.state] === tab;

export function countByTab(list: readonly DownloadSummary[]): Record<DownloadTab, number> {
  const counts: Record<DownloadTab, number> = { all: list.length, active: 0, completed: 0, errors: 0 };
  for (const d of list) counts[TAB_OF[d.state]]++;
  return counts;
}

/**
 * Completed data stays on disk: removing it is "Видалити зі списку", otherwise it is a cancel.
 * `checking` only follows `completed` (ARCH §6), so its files are finished user data too.
 */
export const isFinished = (state: DownloadState): boolean =>
  state === "completed" || state === "seeding" || state === "checking";

/** Counted as active in the status bar and on Огляд: moving data, or verifying files before seeding. */
export const countsAsActive = (state: DownloadState): boolean =>
  state === "downloading" || state === "checking";

/** "Активні" in the status bar and on Огляд. */
export const countActive = (list: readonly DownloadSummary[]): number =>
  list.filter((d) => countsAsActive(d.state)).length;

/** Counted as queued: waiting for a free slot or for the schedule window. */
export const countsAsQueued = (state: DownloadState): boolean => state === "queued" || state === "waiting";

/** "Також видалити файли" is never offered while the files are being verified for seeding (A20). */
export const canDeleteFiles = (state: DownloadState): boolean => state !== "checking";

/** Error text to show: a failed item, or a `completed` torrent whose seeding check failed (`files_changed`). */
export function shownError(d: DownloadSummary): AppError | null {
  return d.state === "error" || d.state === "completed" ? d.error : null;
}

/** Error rows offer Retry, except a browser hand-off whose cookies are gone (DESIGN §3: "потрібен браузер", no Retry). */
export const canRetry = (d: DownloadSummary): boolean =>
  d.state === "error" && d.error?.code !== "browser_auth_required";

/** Pause applies to a running or queued item, resume to a paused one (the row button, its menu and the drawer). */
export const canPause = (d: DownloadSummary): boolean => d.state === "downloading" || d.state === "queued";
export const canResume = (d: DownloadSummary): boolean => d.state === "paused";

/** Seeding torrent that may upload right now (no `seedPause`). */
export const isUploading = (d: DownloadSummary): boolean => d.state === "seeding" && !d.torrent?.seedPause;

const RATIO_DIGITS = 2;

/** Upload ratio = uploaded / size (contract: the UI computes it); null while the size is unknown. */
export function ratioText(uploaded: number, size: number | null, lang: Language): string | null {
  if (!size) return null;
  return (uploaded / size).toLocaleString(localeOf(lang), {
    minimumFractionDigits: RATIO_DIGITS,
    maximumFractionDigits: RATIO_DIGITS,
  });
}

const PERCENT = 100;

/** Floored so 100 % shows only when every byte is in. */
export function percentDone(done: number, size: number | null): number | null {
  if (!size) return null;
  return Math.min(PERCENT, Math.floor((done / size) * PERCENT));
}

/** "3,6 з 6,1 ГБ"; without a known size just the received amount. */
export function progressText(done: number, size: number | null, lang: Language): string {
  if (size === null) return formatBytes(done, lang);
  return translate(lang, "dl.progress", {
    done: bytesValueIn(done, size, lang),
    total: formatBytes(size, lang),
  });
}

/** Share of the files verified while `checking` (FR-037); 0 before the first tick reports it. */
export function checkedPercent(d: DownloadSummary, live: DownloadLive | undefined): number | null {
  return percentDone(live?.checkedBytes ?? 0, d.sizeBytes);
}

interface Segment {
  key: string;
  /** 0..100 of the bar. */
  width: number;
  colour: string;
}

const NEUTRAL_FILL = "var(--sb-text-3)";

/**
 * Progress split into channel colours: live share × done %. Without live shares (paused, before the first tick)
 * the split is unknown, so one segment: the channel's colour when only one carried it, else neutral.
 */
export function progressSegments(
  d: DownloadSummary,
  live: DownloadLive | undefined,
  channels: ReadonlyMap<ChannelId, { colour: string }>,
): Segment[] {
  if (d.state === "checking") {
    return [{ key: "checked", width: checkedPercent(d, live) ?? 0, colour: NEUTRAL_FILL }];
  }
  const done = percentDone(live?.doneBytes ?? d.doneBytes, d.sizeBytes) ?? 0;
  if (live && live.channels.length > 0) {
    return live.channels.map((c) => ({
      key: c.id,
      width: done * c.share,
      colour: channels.get(c.id)?.colour ?? NEUTRAL_FILL,
    }));
  }
  const only = d.channelIds.length === 1 ? channels.get(d.channelIds[0])?.colour : undefined;
  return [{ key: "done", width: done, colour: only ?? NEUTRAL_FILL }];
}

/** Clock time of `date`, plus "сьогодні о 14:32" when it is today (null otherwise). */
function todayAt(date: Date, lang: Language, locale: string): { time: string; today: string | null } {
  // DESIGN uses 24 h clock times in both languages; en-US would otherwise print "01:00 AM".
  const time = date.toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit", hourCycle: "h23" });
  const isToday = date.toDateString() === new Date().toDateString();
  return { time, today: isToday ? translate(lang, "time.today", { time }) : null };
}

/** "сьогодні о 14:32" for today, otherwise a short local date and time. */
export function finishedWhen(at: number, lang: Language, locale: string): string {
  const date = new Date(at);
  return (
    todayAt(date, lang, locale).today ??
    date.toLocaleString(locale, { dateStyle: "medium", timeStyle: "short" })
  );
}

// Indexed by Date.getDay() (0 = Sunday), unlike the contract's Weekday (0 = Monday).
const DAY_KEYS = [
  "schedule.day.sun",
  "schedule.day.mon",
  "schedule.day.tue",
  "schedule.day.wed",
  "schedule.day.thu",
  "schedule.day.fri",
  "schedule.day.sat",
] as const satisfies readonly MessageKey[];

/** Upcoming moment within a week, e.g. a schedule start: "сьогодні о 01:00" or "пн о 01:00". */
export function upcomingWhen(at: number, lang: Language, locale: string): string {
  const date = new Date(at);
  const { time, today } = todayAt(date, lang, locale);
  return today ?? translate(lang, "time.weekdayAt", { day: translate(lang, DAY_KEYS[date.getDay()]), time });
}
