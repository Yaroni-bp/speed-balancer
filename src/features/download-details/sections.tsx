import type { DownloadDetails, DownloadFocusLive, DownloadLive, DownloadSummary } from "@contracts";
import { FolderOpen, Info, Split } from "lucide-react";
import { finishedWhen, ratioText } from "@/features/downloads/model";
import type { ChannelInfo } from "@/features/downloads/RowMeta";
import type { DownloadActions } from "@/features/downloads/use-download-actions";
import { localeOf, useT } from "@/shared/i18n";
import { formatBytes } from "@/shared/lib/format";
import { ICON } from "@/shared/ui/icon";
import { SmallIconButton } from "@/shared/ui/small-icon-button";
import { SpeedValue } from "@/shared/ui/speed-value";
import { type ChannelRow, channelRows } from "./model";
import {
  ChannelCell,
  CopyButton,
  DASH,
  KeyValue,
  Note,
  Section,
  TABLE,
  TD,
  TD_NUM,
  TH,
  TH_NUM,
  Truncated,
} from "./parts";

const NOTE_ICON = "mt-0.5 size-3.5 shrink-0 text-text-2";
const PERCENT = 100;

interface GeneralProps {
  d: DownloadSummary;
  details: DownloadDetails;
  actions: DownloadActions;
}

/** Загальне: size, folder (+ show in folder), link or info-hash (+ copy), added, finished. */
export function GeneralSection({ d, details, actions }: GeneralProps) {
  const { t, lang } = useT();
  const when = (at: number) => finishedWhen(at, lang, localeOf(lang));
  const { source } = details;
  const sourceValue = source.kind === "url" ? source.url : source.infoHash;
  return (
    <Section title={t("drawer.general")}>
      <dl className="m-0">
        <KeyValue label={t("drawer.size")}>
          <span className="tabular">
            {d.sizeBytes === null ? t("dl.sizeUnknown") : formatBytes(d.sizeBytes, lang)}
          </span>
        </KeyValue>
        <KeyValue label={t("drawer.folder")}>
          <Truncated text={d.saveDir} />
          <SmallIconButton
            label={t("dl.showInFolder")}
            disabled={actions.pending.has(d.id)}
            onClick={() => actions.open(d.id, "folder")}
          >
            <FolderOpen {...ICON} />
          </SmallIconButton>
        </KeyValue>
        <KeyValue label={t(source.kind === "url" ? "drawer.source" : "drawer.infoHash")}>
          <Truncated text={sourceValue} className={source.kind === "torrent" ? "tabular" : undefined} />
          <CopyButton value={sourceValue} />
        </KeyValue>
        <KeyValue label={t("drawer.added")}>
          <span className="tabular">{when(d.addedAt)}</span>
        </KeyValue>
        {d.completedAt === null ? null : (
          <KeyValue label={t("drawer.finished")}>
            <span className="tabular">{when(d.completedAt)}</span>
          </KeyValue>
        )}
      </dl>
    </Section>
  );
}

function ShareBar({ rows }: { rows: ChannelRow[] }) {
  if (rows.some((r) => r.share === null)) return null;
  return (
    <div aria-hidden className="mt-0.5 mb-1.5 flex h-1.5 gap-0.5 overflow-hidden rounded-[3px]">
      {rows.map((r) => (
        <i
          key={r.id}
          className="block h-full transition-[width] duration-300 ease-out"
          style={{ width: `${(r.share ?? 0) * PERCENT}%`, background: r.colour }}
        />
      ))}
    </div>
  );
}

interface LiveProps {
  d: DownloadSummary;
  live: DownloadLive | undefined;
  channels: ReadonlyMap<string, ChannelInfo>;
}

/** Канали: share bar + received / speed per channel, updated in place every tick. */
export function ChannelsSection({ d, live, channels }: LiveProps) {
  const { t, lang } = useT();
  const rows = channelRows(d, live, channels);
  if (rows.length === 0) {
    return (
      <Section title={t("drawer.channels")}>
        <p className="m-0 mt-2.5 mb-2 text-[12.5px] text-text-2">{t("drawer.channels.none")}</p>
      </Section>
    );
  }
  return (
    <Section title={t("drawer.channels")}>
      <ShareBar rows={rows} />
      <table className={TABLE}>
        <thead>
          <tr>
            <th className={TH}>{t("col.channel")}</th>
            <th className={TH_NUM}>{t("col.received")}</th>
            <th className={TH_NUM}>{t("col.speed")}</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((r) => (
            <tr key={r.id}>
              <td className={TD}>
                <ChannelCell id={r.id} channels={channels} />
              </td>
              <td className={TD_NUM}>{r.rxBytes === null ? DASH : formatBytes(r.rxBytes, lang)}</td>
              <td className={TD_NUM}>{r.bps === null ? DASH : <SpeedValue bps={r.bps} />}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </Section>
  );
}

interface FocusProps {
  d: DownloadSummary;
  focus: DownloadFocusLive | null;
  channels: ReadonlyMap<string, ChannelInfo>;
  hasChannels: boolean;
}

/** HTTP Частини: per-channel done / active segments + what is left; the single-channel reason replaces them. */
export function SegmentsSection({ d, focus, channels, hasChannels }: FocusProps) {
  const { t } = useT();
  // Nothing assigned yet: the Канали section already says so.
  if (!hasChannels) return null;
  if (d.singleChannelReason) {
    const key = d.singleChannelReason === "noRanges" ? "dl.single.noRanges" : "dl.single.unknownSize";
    return (
      <Section title={t("drawer.segments")}>
        <Note icon={<Split {...ICON} className={NOTE_ICON} />}>{t(key)}</Note>
      </Section>
    );
  }
  const segments = focus?.segments;
  if (!segments) return null;
  return (
    <Section title={t("drawer.segments")}>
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
    </Section>
  );
}

function PeerStats({ d, live }: Pick<LiveProps, "d" | "live">) {
  const tr = useT();
  const torrent = d.torrent;
  if (!torrent) return null;
  const ratio = ratioText(torrent.uploadedBytes, d.sizeBytes, tr.lang);
  const stats: [string, string | number][] = [
    [tr.t("drawer.seeds"), live?.seeds ?? torrent.seeds],
    [tr.t("drawer.uploaded"), formatBytes(torrent.uploadedBytes, tr.lang)],
  ];
  if (ratio !== null) stats.push([tr.t("drawer.ratio"), ratio]);
  return (
    <dl className="m-0 mb-2.5 grid grid-cols-3 gap-2">
      {stats.map(([label, value]) => (
        <div key={label} className="min-w-0">
          <dt className="text-text-2 text-xs">{label}</dt>
          <dd className="tabular m-0 mt-0.5 font-semibold text-[15px]">{value}</dd>
        </div>
      ))}
    </dl>
  );
}

/** Torrent Піри: seeds / uploaded / ratio, peers per channel when the core can tell, and the order fact (FR-029). */
export function PeersSection({ d, live, focus, channels }: Omit<FocusProps, "hasChannels"> & LiveProps) {
  const { t } = useT();
  const perChannel = focus?.peersByChannel;
  return (
    <Section title={t("drawer.peers")}>
      <PeerStats d={d} live={live} />
      {perChannel?.length ? (
        <table className={TABLE}>
          <thead>
            <tr>
              <th className={TH}>{t("col.channel")}</th>
              <th className={TH_NUM}>{t("drawer.peers.col")}</th>
            </tr>
          </thead>
          <tbody>
            {perChannel.map((c) => (
              <tr key={c.id}>
                <td className={TD}>
                  <ChannelCell id={c.id} channels={channels} />
                </td>
                <td className={TD_NUM}>{c.peers}</td>
              </tr>
            ))}
          </tbody>
        </table>
      ) : null}
      <Note icon={<Info {...ICON} className={NOTE_ICON} />}>{t("drawer.order")}</Note>
    </Section>
  );
}
