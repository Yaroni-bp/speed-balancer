import type { StatsRange } from "@contracts";
import { type KeyboardEvent, type MouseEvent, useId, useState } from "react";
import { useT } from "@/shared/i18n";
import { channelColour } from "@/shared/lib/channel-color";
import { cn } from "@/shared/lib/cn";
import { formatBytes, numberFormat } from "@/shared/lib/format";
import { axisTicks, type ChartModel, isLabelled, rangeKey, type StatsChannel, WEEK } from "./model";
import { Swatch } from "./Swatch";
import { useDateLabels } from "./use-date-labels";

const PLOT_H = 200;
/** Bar width as a share of its slot (DESIGN-4 decision 3). */
const BAR_FRACTION: Record<StatsRange, number> = { "7d": 0.44, "30d": 0.62, "12m": 0.56 };
/** A non-zero amount never disappears. */
const MIN_SEG_PX = 2;
/** The readout flips to the left of the band in the right 40 % of the plot. */
const FLIP_AT_PCT = 60;
const pct = (n: number) => `${n.toFixed(3)}%`;
const yOf = (bytes: number, max: number) => PLOT_H - (bytes / max) * PLOT_H;

function fillOf(channel: StatsChannel, patternId: string): string {
  return channel.hatch ? `url(#${patternId}-${channel.colorIndex})` : channelColour(channel.colorIndex);
}

/** One 45° stripe pattern per hatched colorIndex; same look as the CSS swatch. */
function Patterns({ channels, patternId }: { channels: StatsChannel[]; patternId: string }) {
  const hatched = [...new Set(channels.filter((c) => c.hatch).map((c) => c.colorIndex))];
  return (
    <defs>
      {hatched.map((index) => (
        <pattern
          key={index}
          id={`${patternId}-${index}`}
          patternUnits="userSpaceOnUse"
          width="6"
          height="6"
          patternTransform="rotate(45)"
        >
          <rect width="6" height="6" style={{ fill: channelColour(index), fillOpacity: 0.3 }} />
          <rect width="3" height="6" style={{ fill: channelColour(index) }} />
        </pattern>
      ))}
    </defs>
  );
}

interface BarsProps {
  model: ChartModel;
  range: StatsRange;
  patternId: string;
}

function Bars({ model, range, patternId }: BarsProps) {
  const { t, lang } = useT();
  const dates = useDateLabels();
  const slot = 100 / model.buckets.length;
  const width = slot * BAR_FRACTION[range];
  return model.buckets.map((bucket, i) => {
    let top = PLOT_H;
    const date = dates.short(bucket.date, model.monthly);
    return (
      <g key={bucket.date.getTime()}>
        {bucket.down.map((bytes, ci) => {
          const channel = model.channels[ci];
          if (!bytes || !channel) return null;
          const h = Math.max(MIN_SEG_PX, (bytes / model.max) * PLOT_H);
          top -= h;
          const size = formatBytes(bytes, lang);
          return (
            <rect
              key={channel.id}
              x={pct(i * slot + (slot - width) / 2)}
              width={pct(width)}
              y={top}
              height={h}
              className="stroke-surface"
              style={{ fill: fillOf(channel, patternId) }}
            >
              <title>{t("stats.segment.title", { channel: channel.name, date, size })}</title>
            </rect>
          );
        })}
      </g>
    );
  });
}

type Anchor = "start" | "middle" | "end";

/** The first label starts at its slot's left edge and the last ends at the plot's right edge, so neither sticks out. */
function labelPlace(i: number, first: number, n: number): { x: string; anchor: Anchor } {
  if (i === n - 1) return { x: pct(((i + 1) * 100) / n), anchor: "end" };
  if (i === first) return { x: pct((i * 100) / n), anchor: "start" };
  return { x: pct(((i + 0.5) * 100) / n), anchor: "middle" };
}

function XLabels({ model }: { model: ChartModel }) {
  const dates = useDateLabels();
  const n = model.buckets.length;
  const first = model.buckets.findIndex((_, i) => isLabelled(i, n, model.monthly));
  return model.buckets.map((bucket, i) => {
    if (!isLabelled(i, n, model.monthly)) return null;
    const label = dates.axis(model.buckets, i, model.monthly);
    const { x, anchor } = labelPlace(i, first, n);
    const tone = label.today ? "fill-text font-[550]" : "fill-text-3";
    return (
      <g key={bucket.date.getTime()} className={cn("tabular text-[11px]", tone)}>
        <text x={x} y={PLOT_H + 16} textAnchor={anchor}>
          {label.line1}
        </text>
        {label.line2 ? (
          <text x={x} y={PLOT_H + 32} textAnchor={anchor}>
            {label.line2}
          </text>
        ) : null}
      </g>
    );
  });
}

function YAxis({ max }: { max: number }) {
  const { t, lang } = useT();
  const nf = numberFormat(lang, { maximumFractionDigits: 1 });
  return (
    <div aria-hidden className="relative" style={{ height: PLOT_H }}>
      {axisTicks(max).map((tick) => (
        <span
          key={tick.bytes}
          className="tabular absolute right-0 -translate-y-1/2 whitespace-nowrap text-[11px] text-text-3"
          style={{ top: yOf(tick.bytes, max) }}
        >
          {`${nf.format(tick.value)} ${t(tick.unit)}`}
        </span>
      ))}
    </div>
  );
}

function Grid({ max }: { max: number }) {
  return axisTicks(max).map((tick) => {
    const y = yOf(tick.bytes, max);
    return (
      <line
        key={tick.bytes}
        x1="0"
        x2="100%"
        y1={y}
        y2={y}
        className="stroke-line [shape-rendering:crispEdges]"
      />
    );
  });
}

interface ReadoutProps {
  model: ChartModel;
  index: number;
}

/** Value card beside the hovered/selected bucket; one row per channel with a non-zero amount, then the total. */
function Readout({ model, index }: ReadoutProps) {
  const { t, lang } = useT();
  const dates = useDateLabels();
  const bucket = model.buckets[index];
  if (!bucket) return null;
  const slot = 100 / model.buckets.length;
  const flip = (index + 0.5) * slot > FLIP_AT_PCT;
  const position = flip
    ? { right: `calc(${pct(100 - index * slot)} + 8px)` }
    : { left: `calc(${pct((index + 1) * slot)} + 8px)` };
  return (
    <div
      aria-hidden
      className="absolute top-1 z-20 w-max max-w-[260px] min-w-[200px] rounded-md border border-line-strong bg-overlay px-3 py-2.5 text-[12.5px] shadow-pop"
      style={position}
    >
      <b className="mb-1.5 block font-[550] first-letter:uppercase">
        {dates.full(bucket.date, model.monthly)}
      </b>
      <ul className="m-0 flex list-none flex-col gap-1 p-0">
        {model.channels.map((channel, ci) =>
          bucket.down[ci] ? (
            <li key={channel.id} className="flex items-center gap-2 text-text-2">
              <Swatch channel={channel} />
              <span className="min-w-0 flex-1 truncate">{channel.name}</span>
              <span className="tabular text-text">{formatBytes(bucket.down[ci] ?? 0, lang)}</span>
            </li>
          ) : null,
        )}
      </ul>
      <div className="mt-1.5 flex justify-between gap-3 border-line border-t pt-1.5 font-[550]">
        <span>{t("stats.readout.total")}</span>
        <span className="tabular">{formatBytes(bucket.total, lang)}</span>
      </div>
    </div>
  );
}

const STEP_KEYS: Record<string, (current: number, last: number) => number> = {
  ArrowLeft: (c) => Math.max(0, c - 1),
  ArrowRight: (c, last) => Math.min(last, c + 1),
  Home: () => 0,
  End: (_c, last) => last,
};

/** Selected bucket: pointer hover or keyboard (one Tab stop, ← → Home End move, Esc clears). */
function useBucketSelection(count: number) {
  const [active, setActive] = useState<number | null>(null);
  const [focused, setFocused] = useState(false);
  const last = count - 1;
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === "Escape") return setActive(null);
    const step = STEP_KEYS[e.key];
    if (!step) return;
    e.preventDefault();
    setActive((c) => step(c ?? last, last));
  };
  const onMouseMove = (e: MouseEvent<HTMLElement>) => {
    const box = e.currentTarget.getBoundingClientRect();
    const i = Math.floor(((e.clientX - box.left) / box.width) * count);
    setActive(Math.min(last, Math.max(0, i)));
  };
  return {
    active,
    focused,
    handlers: {
      onKeyDown,
      onFocus: () => {
        setFocused(true);
        setActive((c) => c ?? last);
      },
      onBlur: () => {
        setFocused(false);
        setActive(null);
      },
    },
    plotHandlers: { onMouseMove, onMouseLeave: () => !focused && setActive(null) },
  };
}

interface PlotProps {
  model: ChartModel;
  range: StatsRange;
  active: number | null;
  focused: boolean;
}

/** The SVG (summary aria-label, the table holds the numbers) with the hover band; x in %, y in px. */
function Plot({ model, range, active, focused }: PlotProps) {
  const { t, lang } = useT();
  const patternId = `sbh${useId().replace(/[^a-zA-Z0-9]/g, "")}`;
  const slot = 100 / model.buckets.length;
  const labelH = model.buckets.length > WEEK ? 24 : 40;
  const aria = t(model.monthly ? "stats.chart.aria.monthly" : "stats.chart.aria.daily", {
    range: t(rangeKey(range)),
    size: formatBytes(model.sum, lang),
  });
  return (
    <svg
      width="100%"
      height={PLOT_H + labelH}
      role="img"
      aria-label={aria}
      className="block overflow-visible"
    >
      <Patterns channels={model.channels} patternId={patternId} />
      <Grid max={model.max} />
      {active === null ? null : (
        <rect
          x={pct(active * slot)}
          width={pct(slot)}
          y="0"
          height={PLOT_H}
          className={cn("fill-hover", focused && "stroke-2 stroke-focus")}
        />
      )}
      <Bars model={model} range={range} patternId={patternId} />
      <line x1="0" x2="100%" y1={PLOT_H + 0.5} y2={PLOT_H + 0.5} className="stroke-line-strong" />
      <XLabels model={model} />
    </svg>
  );
}

/** Screen-reader line for the keyboard-selected bucket ("5 груд.: разом 2,8 ГБ"). */
function LiveLine({ model, index }: { model: ChartModel; index: number | null }) {
  const { t, lang } = useT();
  const dates = useDateLabels();
  const bucket = index === null ? undefined : model.buckets[index];
  const text = bucket
    ? t("stats.readout.live", {
        date: dates.full(bucket.date, model.monthly),
        size: formatBytes(bucket.total, lang),
      })
    : "";
  return (
    <span role="status" className="sr-only">
      {text}
    </span>
  );
}

interface StatsChartProps {
  model: ChartModel;
  range: StatsRange;
}

/** Stacked bars of downloaded bytes per channel per bucket (DESIGN-4 decisions 1–5); plain SVG, no library. */
export function StatsChart({ model, range }: StatsChartProps) {
  const { t } = useT();
  const hintId = useId();
  const { active, focused, handlers, plotHandlers } = useBucketSelection(model.buckets.length);
  return (
    <div className="flex flex-col gap-3">
      <div
        // biome-ignore lint/a11y/noNoninteractiveTabindex: DESIGN-4 decision 5, the chart is one Tab stop moved with ← → Home End.
        tabIndex={0}
        aria-describedby={hintId}
        className={cn(
          "grid grid-cols-[52px_minmax(0,1fr)] gap-2 rounded-md outline-none",
          focused && "ring-2 ring-focus",
        )}
        {...handlers}
      >
        <YAxis max={model.max} />
        <div className="relative min-w-0" {...plotHandlers}>
          <Plot model={model} range={range} active={active} focused={focused} />
          {active === null ? null : <Readout model={model} index={active} />}
        </div>
        <LiveLine model={model} index={focused ? active : null} />
      </div>
      <p id={hintId} className="m-0 text-text-3 text-xs">
        {t("stats.chart.hint")}
      </p>
    </div>
  );
}
