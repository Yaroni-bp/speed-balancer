import type { StatsTick } from "@contracts";
import { useMemo } from "react";
import { useChannelLive } from "@/features/channels/use-channel-live";
import { useT } from "@/shared/i18n";
import { channelColour } from "@/shared/lib/channel-color";
import { cn } from "@/shared/lib/cn";
import { numberFormat, speedParts } from "@/shared/lib/format";
import { useChannels, useLive, useSession } from "@/shared/store";
import { Badge } from "@/shared/ui/badge";
import { Panel } from "@/shared/ui/panel";
import { SpeedValue } from "@/shared/ui/speed-value";
import { type FlowRow, mergeCurves, ROW_HEIGHT } from "./merge-geometry";

const GAIN_DIGITS = 1;

function useFlowRows(): FlowRow[] {
  const channels = useChannels();
  const live = useChannelLive();
  return useMemo(
    () =>
      channels.map((c) => ({
        id: c.id,
        name: c.name,
        colour: channelColour(c.colorIndex),
        selected: c.selected,
        bps: live.get(c.id)?.bps ?? 0,
        share: live.get(c.id)?.share ?? 0,
      })),
    [channels, live],
  );
}

function Labels({ rows }: { rows: FlowRow[] }) {
  const { t } = useT();
  return (
    <ul className="m-0 flex list-none flex-col p-0 text-right">
      {rows.map((r) => (
        <li key={r.id} style={{ height: ROW_HEIGHT }} className="flex max-w-[180px] flex-col justify-center">
          <b title={r.name} className={cn("truncate font-medium", r.selected ? "text-text" : "text-text-3")}>
            {r.name}
          </b>
          {r.selected ? (
            <SpeedValue bps={r.bps} className="text-sm [&_b]:font-normal [&_b]:text-text-2" />
          ) : (
            <span className="text-sm text-text-3">{t("flow.notSelected")}</span>
          )}
        </li>
      ))}
    </ul>
  );
}

function Diagram({ rows }: { rows: FlowRow[] }) {
  const height = rows.length * ROW_HEIGHT;
  return (
    <svg
      aria-hidden
      viewBox={`0 0 100 ${height}`}
      preserveAspectRatio="none"
      className="block w-full"
      style={{ height }}
    >
      {mergeCurves(rows).map((c) => (
        <path
          key={c.id}
          d={c.d}
          fill="none"
          vectorEffect="non-scaling-stroke"
          stroke={c.stroke ?? "var(--sb-text-3)"}
          strokeDasharray={c.stroke ? undefined : "3 4"}
          style={{ strokeWidth: c.width }}
          className="transition-[stroke-width] duration-300 ease-out"
        />
      ))}
    </svg>
  );
}

const MIN_CARRYING = 2;

/** Gain badge + "fastest alone" caption, or the honest reason there is no gain (T002: no placeholder). */
function TotalCaption({ live, rows }: { live: StatsTick | null; rows: FlowRow[] }) {
  const { t, lang } = useT();
  const active = useSession()?.state === "active";
  // PRODUCT §6: a gain is shown only while two or more selected channels carry data, whatever the tick says.
  const carrying = rows.filter((r) => r.selected && r.bps > 0);
  if (!live || live.gain === null || carrying.length < MIN_CARRYING) {
    const key = live && live.totalBps > 0 ? "flow.single" : "flow.idle";
    return <span className="text-sm text-text-2">{t(key)}</span>;
  }
  const gain = numberFormat(lang, {
    minimumFractionDigits: GAIN_DIGITS,
    maximumFractionDigits: GAIN_DIGITS,
  }).format(live.gain);
  const best = carrying.reduce((top, r) => (r.bps > top.bps ? r : top));
  return (
    <>
      <Badge
        tone={active ? "ember" : "neutral"}
        plain
        tip={t("flow.gain.tip")}
        className="h-auto min-h-[26px] max-w-full whitespace-normal px-2.5 py-1 font-semibold text-sm"
      >
        {t("flow.gain", { gain })}
      </Badge>
      <span className="text-sm text-text-2">
        {t("flow.best", { channel: best.name })}{" "}
        <SpeedValue bps={best.bps} className="[&_b]:font-normal [&_b]:text-text-2" />
      </span>
    </>
  );
}

/** Разом: merge diagram into the total speed; updates in place on every stats tick. */
export function FlowPanel() {
  const { t, lang } = useT();
  const live = useLive();
  const rows = useFlowRows();
  const total = speedParts(live?.totalBps ?? 0, lang);
  const idle = !live || live.totalBps <= 0;
  return (
    // Container query: in a panel narrower than 520 px the total moves under the curves (critique iter-1 upgrade 1).
    <Panel title={t("flow.title")} meta={t("flow.meta")} className="@container">
      <div className="grid flex-1 grid-cols-[auto_minmax(48px,1fr)_auto] items-center gap-2 pt-1 pr-5 pb-4 pl-4 max-[999px]:pr-3.5 max-[999px]:pl-3 @max-[520px]:grid-cols-[auto_minmax(48px,1fr)]">
        <Labels rows={rows} />
        <Diagram rows={rows} />
        <div className="flex min-w-0 flex-col items-start gap-1.5 @min-[520px]:max-w-[260px] @min-[520px]:max-[999px]:max-w-[190px] @max-[520px]:col-span-2 @max-[520px]:pt-2">
          <div
            className={cn(
              "tabular whitespace-nowrap font-semibold text-display max-[999px]:text-[38px]",
              idle && "text-text-3",
            )}
          >
            {total.value}
            <span className="ml-1 font-normal text-base text-text-2 tracking-normal">{total.unit}</span>
          </div>
          <TotalCaption live={live} rows={rows} />
        </div>
      </div>
    </Panel>
  );
}
