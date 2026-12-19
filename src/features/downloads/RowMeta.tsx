import type { ChannelId, DownloadLive, DownloadState, DownloadSummary, WaitReason } from "@contracts";
import { Clock, Database, type LucideIcon, Pause, Split, Upload } from "lucide-react";
import { Fragment, type ReactNode } from "react";
import { localeOf, type MessageKey, type Translator, useT } from "@/shared/i18n";
import { formatBytes, formatEta } from "@/shared/lib/format";
import { useScheduleStatus } from "@/shared/store";
import { Badge, type BadgeTone } from "@/shared/ui/badge";
import { checkedPercent, finishedWhen, percentDone, progressText, ratioText, upcomingWhen } from "./model";

const BADGE = "h-5 px-[7px]";
const PERCENT = 100;

export interface ChannelInfo {
  name: string;
  colour: string;
}

interface MetaProps {
  d: DownloadSummary;
  live: DownloadLive | undefined;
  channels: ReadonlyMap<ChannelId, ChannelInfo>;
}

interface Part {
  key: string;
  node: ReactNode;
}

/** `nextStartAt` from ScheduleStatus: when a `waiting` item will start. */
type Ctx = MetaProps & { tr: Translator; nextStartAt: number | null | undefined };

const part = (key: string, node: ReactNode): Part => ({ key, node });
const num = (key: string, text: string): Part => part(key, <span className="tabular">{text}</span>);
const pct = (share: number) => Math.round(share * PERCENT);

/** "2 канали ● 67 % ● 33 %": the per-channel shares are shown only while live shares exist. */
function ChannelsPart({ d, live, channels }: MetaProps) {
  const { t } = useT();
  const shares = live?.channels ?? [];
  const share = (id: ChannelId, value: number) =>
    t("dl.share", { channel: channels.get(id)?.name ?? "", p: t("dl.percent", { p: pct(value) }) });
  const title = shares.map((c) => share(c.id, c.share)).join(" · ");
  return (
    <span className="tabular" title={title || undefined}>
      {t("dl.channels", { n: Math.max(d.channelIds.length, shares.length) })}
      {shares.map((c) => (
        <Fragment key={c.id}>
          {" "}
          <i
            aria-hidden
            className="mr-[3px] ml-1 inline-block size-[7px] rounded-full"
            style={{ background: channels.get(c.id)?.colour }}
          />
          {t("dl.percent", { p: pct(c.share) })}
        </Fragment>
      ))}
    </span>
  );
}

/** Channels part, or the single-channel reason that replaces it. */
function channelPart(ctx: Ctx): Part | null {
  const { d, live, tr } = ctx;
  if (d.singleChannelReason) {
    const key = d.singleChannelReason === "noRanges" ? "dl.single.noRanges" : "dl.single.unknownSize";
    return part(
      "single",
      <span className="inline-flex items-center gap-1">
        <Split aria-hidden className="size-3.5 text-text-3" strokeWidth={1.6} />
        {tr.t(key)}
      </span>,
    );
  }
  if (d.channelIds.length === 0 && !live?.channels.length) return null;
  return part("channels", <ChannelsPart d={d} live={live} channels={ctx.channels} />);
}

function peersPart({ d, live, tr }: Ctx): Part | null {
  if (!d.torrent) return null;
  const peers = live?.peers ?? d.torrent.peers;
  const seeds = live?.seeds ?? d.torrent.seeds;
  return num("peers", tr.t("dl.peers", { peers, seeds }));
}

function lookingPart({ d, tr }: Ctx): Part | null {
  if (!d.torrent?.lookingForPeers) return null;
  return part(
    "looking",
    <Badge tone="info" tip={tr.t("state.lookingForPeers.tip")} className={BADGE}>
      {tr.t("state.lookingForPeers")}
    </Badge>,
  );
}

function progressParts({ d, live, tr }: Ctx): Part[] {
  const done = live?.doneBytes ?? d.doneBytes;
  const p = percentDone(done, d.sizeBytes);
  const parts = [num("progress", progressText(done, d.sizeBytes, tr.lang))];
  if (p !== null) parts.push(num("percent", tr.t("dl.percent", { p })));
  return parts;
}

const badge = (ctx: Ctx, tone: BadgeTone, key: MessageKey, icon?: LucideIcon) =>
  part(
    "state",
    <Badge tone={tone} icon={icon} className={BADGE}>
      {ctx.tr.t(key)}
    </Badge>,
  );

const sizePart = ({ d, tr }: Ctx) =>
  num("size", d.sizeBytes === null ? tr.t("dl.sizeUnknown") : formatBytes(d.sizeBytes, tr.lang));

function completedPart({ d, tr }: Ctx): Part {
  const size = formatBytes(d.sizeBytes ?? d.doneBytes, tr.lang);
  if (d.completedAt === null) return num("done", size);
  return num(
    "done",
    tr.t("dl.completedMeta", { size, when: finishedWhen(d.completedAt, tr.lang, localeOf(tr.lang)) }),
  );
}

function etaPart({ live, tr }: Ctx): Part | null {
  if (live?.etaSec == null) return null;
  return num("eta", tr.t("dl.eta", { eta: formatEta(live.etaSec, tr.lang) }));
}

/** Badge whose tooltip says why the item is held and what to do (waiting, checking). */
const tipBadge = (tone: BadgeTone, text: string, tip: string, icon?: LucideIcon) =>
  part(
    "state",
    <Badge tone={tone} icon={icon} tip={tip} className={BADGE}>
      {text}
    </Badge>,
  );

/** "Чекає розкладу · старт пн о 01:00". */
function scheduleWaitParts(c: Ctx): (Part | null)[] {
  const { tr, nextStartAt } = c;
  const when = nextStartAt == null ? null : upcomingWhen(nextStartAt, tr.lang, localeOf(tr.lang));
  return [
    tipBadge("neutral", tr.t("state.waitingSchedule"), tr.t("state.waitingSchedule.tip"), Clock),
    when ? part("when", tr.t("dl.waitingFrom", { when })) : null,
  ];
}

// The schedule start time is not shown for a data-cap wait: the item stays held after the window opens.
const WAIT_PARTS: Record<WaitReason, (c: Ctx) => (Part | null)[]> = {
  schedule: scheduleWaitParts,
  dataCap: (c) => [badge(c, "neutral", "state.waitingCap", Database)],
};

/** Why the item is held, plus what is already in when the item was started before. */
function waitingParts(c: Ctx): (Part | null)[] {
  const { d } = c;
  return [
    ...WAIT_PARTS[d.waitReason ?? "schedule"](c),
    ...(d.doneBytes > 0 ? progressParts({ ...c, live: undefined }) : [sizePart(c)]),
  ];
}

function checkingParts(c: Ctx): Part[] {
  const p = checkedPercent(c.d, c.live) ?? 0;
  return [
    tipBadge("info", c.tr.t("state.checkingFiles", { p }), c.tr.t("state.checkingFiles.tip")),
    sizePart(c),
  ];
}

/** "Роздача · 1,3 ГБ · віддано 412 МБ · рейтинг 0,31 · піри"; a paused seed swaps the badge and drops the peers. */
function seedingParts(c: Ctx): (Part | null)[] {
  const { d, tr } = c;
  const uploaded = d.torrent?.uploadedBytes ?? 0;
  const ratio = ratioText(uploaded, d.sizeBytes, tr.lang);
  const paused = Boolean(d.torrent?.seedPause);
  return [
    paused ? badge(c, "warn", "state.seedingPaused") : badge(c, "ok", "state.seeding", Upload),
    sizePart(c),
    num("uploaded", tr.t("dl.uploaded", { size: formatBytes(uploaded, tr.lang) })),
    ratio === null ? null : num("ratio", tr.t("dl.ratio", { r: ratio })),
    paused ? null : peersPart(c),
  ];
}

/** A failed seeding check leaves the item `completed` with `files_changed`: error badge, no Retry (DES-2). */
const completedParts = (c: Ctx): Part[] =>
  c.d.error
    ? [badge(c, "err", "state.error"), sizePart(c)]
    : [badge(c, "ok", "state.completed"), completedPart(c)];

const PARTS: Record<DownloadState, (ctx: Ctx) => (Part | null)[]> = {
  downloading: (c) => [
    lookingPart(c),
    ...progressParts(c),
    etaPart(c),
    c.d.torrent ? peersPart(c) : channelPart(c),
  ],
  queued: (c) => [
    badge(c, "neutral", "state.queued", Clock),
    sizePart(c),
    part("hint", c.tr.t("dl.queuedHint")),
  ],
  probing: (c) =>
    c.d.kind === "torrent"
      ? [badge(c, "info", "state.metadata")]
      : [badge(c, "info", "state.probing"), sizePart(c)],
  paused: (c) => [badge(c, "neutral", "state.paused", Pause), ...progressParts({ ...c, live: undefined })],
  waiting: waitingParts,
  checking: checkingParts,
  error: (c) => [
    badge(c, "err", "state.error"),
    num("progress", progressText(c.d.doneBytes, c.d.sizeBytes, c.tr.lang)),
  ],
  seeding: seedingParts,
  completed: completedParts,
};

/** Meta line under the name: state badge + numbers, joined by a muted "·" (layout separator, not copy). */
export function RowMeta(props: MetaProps) {
  const tr = useT();
  const nextStartAt = useScheduleStatus()?.nextStartAt;
  const parts = PARTS[props.d.state]({ ...props, tr, nextStartAt }).filter((p): p is Part => p !== null);
  return (
    <div className="mt-0.5 flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-sm text-text-2">
      {/* The "·" sits in the next item's box, so it wraps with that item and never dangles at a line end. */}
      {parts.map(({ key, node }, i) =>
        i === 0 ? (
          <Fragment key={key}>{node}</Fragment>
        ) : (
          <span key={key} className="inline-flex min-w-0 items-center gap-1.5">
            <span aria-hidden className="text-text-3">
              ·
            </span>
            {node}
          </span>
        ),
      )}
    </div>
  );
}
