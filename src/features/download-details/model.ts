import type {
  ActivePart,
  ChannelId,
  DownloadFocusLive,
  DownloadLive,
  DownloadState,
  DownloadSummary,
  TorrentFileDetail,
} from "@contracts";
import { Clock, Database, type LucideIcon, Pause, Upload } from "lucide-react";
import {
  checkedPercent,
  finishedWhen,
  percentDone,
  progressText,
  upcomingWhen,
} from "@/features/downloads/model";
import type { ChannelInfo } from "@/features/downloads/RowMeta";
import { localeOf, type MessageKey, type Translator } from "@/shared/i18n";
import { formatBytes, formatEta } from "@/shared/lib/format";
import type { BadgeTone } from "@/shared/ui/badge";

interface StatusBadge {
  tone: BadgeTone;
  text: string;
  icon?: LucideIcon;
}

const STATE_BADGE: Record<DownloadState, { tone: BadgeTone; key: MessageKey; icon?: LucideIcon }> = {
  queued: { tone: "neutral", key: "state.queued", icon: Clock },
  probing: { tone: "info", key: "state.probing" },
  downloading: { tone: "info", key: "state.downloading" },
  paused: { tone: "neutral", key: "state.paused", icon: Pause },
  waiting: { tone: "neutral", key: "state.waitingSchedule", icon: Clock },
  checking: { tone: "info", key: "state.checkingFiles" },
  completed: { tone: "ok", key: "state.completed" },
  error: { tone: "err", key: "state.error" },
  seeding: { tone: "ok", key: "state.seeding", icon: Upload },
};

/** Head badge: the same words and tones as the row (DESIGN §3 badge map). */
export function statusBadge(
  d: DownloadSummary,
  live: DownloadLive | undefined,
  { t }: Translator,
): StatusBadge {
  if (d.state === "seeding" && d.torrent?.seedPause) return { tone: "warn", text: t("state.seedingPaused") };
  // A failed seeding check leaves the item `completed` with `files_changed` (contract): the row shows an error.
  if (d.state === "completed" && d.error) return { tone: "err", text: t("state.error") };
  if (d.state === "probing" && d.kind === "torrent") return { tone: "info", text: t("state.metadata") };
  if (d.state === "waiting" && d.waitReason === "dataCap") {
    return { tone: "neutral", icon: Database, text: t("state.waitingCap") };
  }
  const { tone, key, icon } = STATE_BADGE[d.state];
  return { tone, icon, text: t(key, { p: checkedPercent(d, live) ?? 0 }) };
}

const sizeText = (d: DownloadSummary, { t, lang }: Translator) =>
  d.sizeBytes === null ? t("dl.sizeUnknown") : formatBytes(d.sizeBytes, lang);

function progressParts(d: DownloadSummary, done: number, tr: Translator): string[] {
  const p = percentDone(done, d.sizeBytes);
  const parts = [progressText(done, d.sizeBytes, tr.lang)];
  if (p !== null) parts.push(tr.t("dl.percent", { p }));
  return parts;
}

function finishedParts(d: DownloadSummary, tr: Translator): string[] {
  const size = formatBytes(d.sizeBytes ?? d.doneBytes, tr.lang);
  if (d.completedAt === null) return [size];
  return [tr.t("dl.completedMeta", { size, when: finishedWhen(d.completedAt, tr.lang, localeOf(tr.lang)) })];
}

interface LineCtx {
  d: DownloadSummary;
  live: DownloadLive | undefined;
  tr: Translator;
  nextStartAt: number | null | undefined;
}

function downloadingParts({ d, live, tr }: LineCtx): string[] {
  const parts = progressParts(d, live?.doneBytes ?? d.doneBytes, tr);
  if (live?.etaSec != null) parts.push(tr.t("dl.eta", { eta: formatEta(live.etaSec, tr.lang) }));
  return parts;
}

function waitingParts({ d, tr, nextStartAt }: LineCtx): string[] {
  const parts = d.doneBytes > 0 ? progressParts(d, d.doneBytes, tr) : [sizeText(d, tr)];
  // A data-cap wait is not released by the schedule window, so its start time would mislead.
  if (nextStartAt != null && d.waitReason !== "dataCap") {
    parts.push(tr.t("dl.waitingFrom", { when: upcomingWhen(nextStartAt, tr.lang, localeOf(tr.lang)) }));
  }
  return parts;
}

const LINE: Record<DownloadState, (c: LineCtx) => string[]> = {
  downloading: downloadingParts,
  paused: (c) => progressParts(c.d, c.d.doneBytes, c.tr),
  error: (c) => progressParts(c.d, c.d.doneBytes, c.tr),
  waiting: waitingParts,
  queued: (c) => [sizeText(c.d, c.tr)],
  probing: (c) => [sizeText(c.d, c.tr)],
  checking: (c) => [sizeText(c.d, c.tr)],
  completed: (c) => finishedParts(c.d, c.tr),
  seeding: (c) => finishedParts(c.d, c.tr),
};

/** Text above the drawer's progress bar ("3,6 з 6,1 ГБ · 58 % · залишилось 2 хв"); the badge sits in the head. */
export const progressLine = (c: LineCtx): string[] => LINE[c.d.state](c);

export interface ChannelRow {
  id: ChannelId;
  colour: string;
  /** Null without live numbers (paused, finished): shown as "—", never as 0. */
  rxBytes: number | null;
  bps: number | null;
  share: number | null;
}

/** Live per-channel numbers while moving; otherwise the channels the item used, without numbers. */
export function channelRows(
  d: DownloadSummary,
  live: DownloadLive | undefined,
  info: ReadonlyMap<ChannelId, ChannelInfo>,
): ChannelRow[] {
  const named = (id: ChannelId) => ({ id, colour: info.get(id)?.colour ?? "" });
  if (live && live.channels.length > 0) {
    return live.channels.map((c) => ({ ...named(c.id), rxBytes: c.rxBytes, bps: c.bps, share: c.share }));
  }
  return d.channelIds.map((id) => ({ ...named(id), rxBytes: null, bps: null, share: null }));
}

/** "Обрано 5 з 6 · 38,2 ГБ" over the file list. */
export function filesSummary(files: readonly TorrentFileDetail[], tr: Translator): string {
  let selected = 0;
  let bytes = 0;
  for (const f of files) {
    if (!f.selected) continue;
    selected++;
    bytes += f.sizeBytes;
  }
  return tr.t("add.torrent.files.summary", {
    selected,
    total: files.length,
    size: formatBytes(bytes, tr.lang),
  });
}

const FULL = 100;

/**
 * Percent of one file, or null when unknown yet. `fileDoneBytes` null after a focus tick = every file is done
 * (contract); before the first tick only a finished item is known to be complete.
 */
export function filePercent(
  d: DownloadSummary,
  file: TorrentFileDetail,
  position: number,
  focus: DownloadFocusLive | null,
): number | null {
  if (d.state === "completed" || d.state === "seeding") return FULL;
  if (!focus) return null;
  const done = focus.fileDoneBytes?.[position];
  if (focus.fileDoneBytes === null) return FULL;
  if (done === undefined) return null;
  return percentDone(done, file.sizeBytes) ?? FULL;
}

/** Left edge and width of a byte range on a bar of the whole file. */
export const spanStyle = (start: number, end: number, size: number) => ({
  left: `${(start / size) * FULL}%`,
  width: `${((end - start) / size) * FULL}%`,
});

export interface FilePart extends ActivePart {
  key: string;
}

/** Two racing connections may share channel and start, so only the position in the list is unique. */
export const fileParts = (parts: readonly ActivePart[]): FilePart[] =>
  parts.map((p, i) => ({ ...p, key: `part-${i}` }));

/** Later = on top: shared bytes of racing parts take the colour of the larger `pos` (tie: first in the list). */
export const inPaintOrder = (parts: readonly FilePart[]): FilePart[] =>
  parts
    .filter((p) => p.pos > p.start)
    .reverse()
    .sort((a, b) => a.pos - b.pos);
