import type { Channel, ChannelHealth, ChannelShare, ChannelType } from "@contracts";
import { EthernetPort, type LucideIcon, Network, Shield, Smartphone, Wifi } from "lucide-react";
import type { ReactNode } from "react";
import { formatLimit, LimitIcon } from "@/features/speed-limit/model";
import { type MessageKey, useT } from "@/shared/i18n";
import { CHANNEL_OFF_COLOUR } from "@/shared/lib/channel-color";
import { cn } from "@/shared/lib/cn";
import { Badge, type BadgeTone } from "@/shared/ui/badge";
import { Checkbox } from "@/shared/ui/checkbox";
import { BytesValue, SpeedValue } from "@/shared/ui/speed-value";
import { CapLine, CapUnreadableLine } from "./CapLine";
import { ChannelMenu } from "./ChannelMenu";
import { capDate } from "./cap-model";

const TYPE_ICON: Record<ChannelType, LucideIcon> = {
  ethernet: EthernetPort,
  wifi: Wifi,
  usbPhone: Smartphone,
  other: Network,
};

const HEALTH: Record<ChannelHealth, { tone: BadgeTone; key: MessageKey; tip: MessageKey }> = {
  ok: { tone: "ok", key: "health.ok", tip: "health.ok.tip" },
  checking: { tone: "info", key: "health.checking", tip: "health.checking.tip" },
  noInternet: { tone: "warn", key: "health.noInternet", tip: "health.noInternet.tip" },
  disconnected: { tone: "neutral", key: "health.disconnected", tip: "health.disconnected.tip" },
};

const PERCENT = 100;
const CELL = "px-3 py-0 align-middle";
const DASH = "—";
// Fixed narrow share column so the Канал column keeps the room at <= 1199 px (final P1-2).
export const SHARE_COL = "w-[180px] max-[1199px]:w-[128px] max-[859px]:hidden";
/** "Отримано" only in the maximized window (DESIGN §4, >= 1440 px). */
export const RECEIVED_COL = "w-[110px] hidden min-[1440px]:table-cell";

interface ChannelRowProps {
  channel: Channel;
  colour: string;
  live: ChannelShare | undefined;
  pending: boolean;
  /** Backup waiting behind a working main channel while the session runs (share cell "Напоготові"). */
  standby: boolean;
  onToggle: (channel: Channel) => void;
}

// DESIGN §3 Channel row tags: 18 px, radius 4; "Лімітний" warn, "Резерв" / "≤ 1 МБ/с" neutral.
const TAG = "h-[18px] rounded-xs px-1.5 text-2xs";

/** Sub-line tags after the IP: Лімітний · Резерв · ≤ N МБ/с. */
function Tags({ channel }: { channel: Channel }) {
  const { t, lang } = useT();
  const limit = channel.limitBps === null ? null : formatLimit(channel.limitBps, lang);
  return (
    <>
      {channel.metered ? (
        <Badge tone="warn" plain tip={t("channel.metered.tip")} className={TAG}>
          {t("channel.metered")}
        </Badge>
      ) : null}
      {channel.role === "backup" ? (
        <Badge tone="neutral" plain tip={t("channel.tag.backup.tip")} className={TAG}>
          {t("channel.tag.backup")}
        </Badge>
      ) : null}
      {limit ? (
        <Badge
          tone="neutral"
          plain
          tip={t("channel.tag.limit.tip", { value: limit })}
          className={cn(TAG, "gap-[3px]")}
        >
          <LimitIcon aria-hidden className="size-[11px]" strokeWidth={1.6} />
          {t("channel.tag.limit", { value: limit })}
        </Badge>
      ) : null}
    </>
  );
}

function SelectBox({
  channel,
  pending,
  onToggle,
}: Pick<ChannelRowProps, "channel" | "pending" | "onToggle">) {
  const { t } = useT();
  return (
    <Checkbox
      checked={channel.selected}
      aria-label={t("channel.use", { channel: channel.name })}
      disabled={pending}
      onChange={() => onToggle(channel)}
    />
  );
}

/** Third line: usage, or the unreadable-cap warning in the same line style (full bar: counted as used up). */
function RowCap({ channel }: { channel: Channel }) {
  if (channel.capInvalid) return <CapUnreadableLine />;
  return channel.cap ? <CapLine cap={channel.cap} size="row" /> : null;
}

function ChannelCell({ channel, colour }: { channel: Channel; colour: string }) {
  const Icon = TYPE_ICON[channel.type];
  const ip = channel.ipv4 ?? channel.ipv6 ?? DASH;
  return (
    <div className="flex min-w-0 items-center gap-3">
      <span
        className={cn(
          "grid size-[30px] shrink-0 place-items-center rounded-sm",
          channel.selected ? "text-ch-ink" : "text-text-2",
          channel.health === "disconnected" && "opacity-45",
        )}
        style={{ background: channel.selected ? colour : CHANNEL_OFF_COLOUR }}
      >
        <Icon aria-hidden className="size-4" strokeWidth={1.6} />
      </span>
      <div className="min-w-0">
        <div title={channel.name} className={cn("truncate font-medium", !channel.selected && "text-text-2")}>
          {channel.name}
        </div>
        <div className="tabular flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-sm text-text-3">
          <span className="shrink-0">{ip}</span>
          <Tags channel={channel} />
        </div>
        <RowCap channel={channel} />
      </div>
    </div>
  );
}

function StateBadge({ channel }: { channel: Channel }) {
  const { t, lang } = useT();
  // The engine counts an unreadable cap as reached; its tip has no date to name.
  if (channel.capInvalid) {
    return (
      <Badge tone="warn" tip={t("cap.unreadable.tip")}>
        {t("health.capped")}
      </Badge>
    );
  }
  if (channel.cap?.reached) {
    return (
      <Badge tone="warn" tip={t("health.capped.tip", { date: capDate(channel.cap.resetsAt, lang) })}>
        {t("health.capped")}
      </Badge>
    );
  }
  if (channel.bindFailed) {
    return (
      <Badge tone="warn" tip={t("channel.bindFailed.tip")}>
        {t("channel.bindFailed")}
      </Badge>
    );
  }
  const health = HEALTH[channel.health];
  return (
    <Badge tone={health.tone} tip={t(health.tip)}>
      {t(health.key)}
    </Badge>
  );
}

function ShareBar({ share, colour }: { share: number; colour: string }) {
  const { t } = useT();
  const pct = Math.round(share * PERCENT);
  return (
    <div className="flex items-center gap-2.5">
      <div className="h-1.5 min-w-[60px] flex-1 overflow-hidden rounded-[3px] bg-track">
        <i
          className="block h-full rounded-[3px] transition-[width] duration-300 ease-out"
          style={{ width: `${pct}%`, background: colour }}
        />
      </div>
      <span className="tabular w-10 whitespace-nowrap text-right">{t("dl.percent", { p: pct })}</span>
    </div>
  );
}

/** Neutral text + shield (DESIGN §3), with the tooltip reachable by keyboard like every badge tip. */
function Standby() {
  const { t } = useT();
  return (
    <Badge
      tone="neutral"
      icon={Shield}
      tip={t("channel.standby.tip")}
      className="bg-transparent px-0 text-sm"
    >
      {t("channel.standby")}
    </Badge>
  );
}

type TrafficProps = Pick<ChannelRowProps, "channel" | "colour" | "live" | "standby">;

/** Bytes received via this channel (`ChannelShare.rxBytes`); "—" until the first tick. */
function ReceivedCell({ live }: Pick<TrafficProps, "live">) {
  return (
    <td className={cn(CELL, RECEIVED_COL, "text-right")}>
      {live ? <BytesValue bytes={live.rxBytes} /> : <span className="text-text-3">{DASH}</span>}
    </td>
  );
}

/** No live numbers for an unselected, capped or standby channel: "—" plus the reason in the share cell. */
function IdleCells({ channel, standby }: Pick<TrafficProps, "channel" | "standby">) {
  const { t } = useT();
  const shareCell = cn(CELL, "max-[859px]:hidden text-text-3");
  let share: ReactNode = DASH;
  if (!channel.selected) share = t("channel.notSelected");
  else if (standby) share = <Standby />;
  return (
    <>
      <td className={cn(CELL, "text-right text-text-3")}>{DASH}</td>
      <td className={shareCell}>{share}</td>
    </>
  );
}

function TrafficCells({ channel, colour, live, standby }: TrafficProps) {
  const shareCell = cn(CELL, "max-[859px]:hidden");
  if (!channel.selected || standby || channel.cap?.reached || channel.capInvalid) {
    return <IdleCells channel={channel} standby={standby} />;
  }
  return (
    <>
      <td className={cn(CELL, "text-right")}>{live ? <SpeedValue bps={live.bps} /> : DASH}</td>
      <td className={shareCell}>{live ? <ShareBar share={live.share} colour={colour} /> : DASH}</td>
    </>
  );
}

/** One channel: select · tile + name + IP (+ metered) · status · speed · share · ⋯ (DESIGN §3 channel table). */
export function ChannelRow({ channel, colour, live, pending, standby, onToggle }: ChannelRowProps) {
  const gone = channel.health === "disconnected";
  return (
    <tr
      className={cn(
        "border-line border-t hover:bg-row-hover",
        channel.cap || channel.capInvalid ? "h-[62px]" : "h-[52px]",
        gone && "text-text-3",
      )}
    >
      <td className="w-11 py-0 pr-1 pl-4 align-middle">
        <SelectBox channel={channel} pending={pending} onToggle={onToggle} />
      </td>
      <td className={cn(CELL, "max-w-0")}>
        <ChannelCell channel={channel} colour={colour} />
      </td>
      <td className={CELL}>
        <StateBadge channel={channel} />
      </td>
      <TrafficCells channel={channel} colour={colour} live={live} standby={standby} />
      <ReceivedCell live={live} />
      <td className="w-12 py-0 pr-3 text-right align-middle">
        <ChannelMenu channel={channel} pending={pending} onToggle={onToggle} />
      </td>
    </tr>
  );
}
