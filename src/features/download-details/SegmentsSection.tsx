import type {
  ActivePart,
  ByteRange,
  ChannelId,
  DownloadLive,
  DownloadSummary,
  SegmentCounts,
} from "@contracts";
import { Split } from "lucide-react";
import { percentDone, progressText } from "@/features/downloads/model";
import type { ChannelInfo } from "@/features/downloads/RowMeta";
import { useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { ICON } from "@/shared/ui/icon";
import { type FilePart, fileParts, inPaintOrder, spanStyle } from "./model";
import { ChannelCell, NOTE_ICON, Note, Section, TABLE, TD, TD_NUM, TH, TH_NUM } from "./parts";

type Channels = ReadonlyMap<ChannelId, ChannelInfo>;

const FULL = 100;
const NO_PARTS: ActivePart[] = [];
// Column heads stay visible while the part list scrolls under them.
const STICKY = "sticky top-0 bg-overlay";

interface FileBarProps {
  label: string;
  size: number | null;
  ranges: readonly ByteRange[];
  parts: readonly FilePart[];
  channels: Channels;
}

/** The whole file: finished ranges, then each active part's received bytes in its channel colour; the rest is track. */
function FileBar({ label, size, ranges, parts, channels }: FileBarProps) {
  return (
    <div
      role="img"
      aria-label={label}
      className="relative mt-0.5 mb-1.5 h-1.5 overflow-hidden rounded-[3px] bg-track"
    >
      {size
        ? ranges.map(([start, end]) => (
            <i key={start} className="absolute inset-y-0 bg-text-3" style={spanStyle(start, end, size)} />
          ))
        : null}
      {size
        ? inPaintOrder(parts).map((p) => (
            <i
              key={p.key}
              className="absolute inset-y-0 min-w-0.5"
              style={{ ...spanStyle(p.start, p.pos, size), background: channels.get(p.channelId)?.colour }}
            />
          ))
        : null}
    </div>
  );
}

function ChannelCounts({ segments, channels }: { segments: SegmentCounts; channels: Channels }) {
  const { t } = useT();
  return (
    <>
      <table className={TABLE}>
        <thead>
          <tr>
            <th className={TH}>{t("col.channel")}</th>
            <th className={TH_NUM}>{t("drawer.segments.done")}</th>
            <th className={TH_NUM}>{t("drawer.segments.active")}</th>
          </tr>
        </thead>
        <tbody>
          {segments.perChannel.map((c) => (
            <tr key={c.id}>
              <td className={TD}>
                <ChannelCell id={c.id} channels={channels} />
              </td>
              <td className={TD_NUM}>{c.done}</td>
              <td className={TD_NUM}>{c.active}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <p className="tabular m-0 my-2 text-[12.5px] text-text-2">
        {t("drawer.segments.left", { n: segments.remaining })}
      </p>
    </>
  );
}

/** Fixed height, so the drawer stays still while the number of parts changes every second. */
function ActiveParts({ parts, channels }: { parts: readonly FilePart[]; channels: Channels }) {
  const { t, lang } = useT();
  return (
    <section
      aria-label={t("drawer.segments.list")}
      // biome-ignore lint/a11y/noNoninteractiveTabindex: a scroll area must be reachable from the keyboard.
      tabIndex={0}
      className="mb-2 h-[200px] overflow-y-scroll overscroll-contain"
    >
      <table className={TABLE}>
        <thead>
          <tr>
            <th className={cn(TH, STICKY)}>{t("col.channel")}</th>
            <th className={cn(TH_NUM, STICKY, "w-16")}>{t("drawer.segments.progress")}</th>
            <th className={cn(TH_NUM, STICKY, "w-36")}>{t("col.received")}</th>
          </tr>
        </thead>
        <tbody>
          {parts.map((p) => (
            <tr key={p.key}>
              <td className={TD}>
                <ChannelCell id={p.channelId} channels={channels} />
              </td>
              <td className={TD_NUM}>
                {t("dl.percent", { p: percentDone(p.pos - p.start, p.end - p.start) ?? 0 })}
              </td>
              <td className={TD_NUM}>{progressText(p.pos - p.start, p.end - p.start, lang)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}

interface SegmentsProps {
  d: DownloadSummary;
  live: DownloadLive | undefined;
  /** Counts of the last tick, if it carried any. */
  segments: SegmentCounts | null;
  savedRanges: ByteRange[] | null;
  /** The saved ranges were fetched for an earlier state; the refetch is on its way. */
  savedStale: boolean;
  channels: Channels;
}

/** HTTP Частини (ARCHITECTURE §17 "UI source"): the single-channel reason, else live parts, else saved ranges. */
export function SegmentsSection({ d, live, segments, savedRanges, savedStale, channels }: SegmentsProps) {
  const { t } = useT();
  if (d.singleChannelReason) {
    const key = d.singleChannelReason === "noRanges" ? "dl.single.noRanges" : "dl.single.unknownSize";
    return (
      <Section title={t("drawer.segments")}>
        <Note icon={<Split {...ICON} className={NOTE_ICON} />}>{t(key)}</Note>
      </Section>
    );
  }
  const running = d.state === "downloading" ? segments : null;
  // Right after a stop the last live ranges are newer than the saved copy, so the bar never jumps back.
  const ranges = (running ?? (savedStale ? segments : null))?.doneRanges ?? savedRanges ?? [];
  const parts = fileParts(running?.activeParts ?? NO_PARTS);
  const percent =
    d.state === "completed" ? FULL : (percentDone(live?.doneBytes ?? d.doneBytes, d.sizeBytes) ?? 0);
  const label = t("drawer.segments.bar", { p: percent, n: running?.active ?? 0 });
  return (
    <Section title={t("drawer.segments")}>
      <FileBar {...{ label, ranges, parts, channels }} size={d.sizeBytes} />
      {running ? <ChannelCounts segments={running} channels={channels} /> : null}
      {running ? <ActiveParts parts={parts} channels={channels} /> : null}
    </Section>
  );
}
