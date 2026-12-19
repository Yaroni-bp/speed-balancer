import type { StatsRange, UsageChannel, UsageHistory } from "@contracts";
import type { MessageKey } from "@/shared/i18n";
import { GIB, KIB, MIB } from "@/shared/lib/format";

/** A channel as drawn: the contract entry plus the DESIGN §2.1 "slot 9+" hatch for a repeated colorIndex. */
export interface StatsChannel extends UsageChannel {
  hatch: boolean;
}

/** One bucket as drawn: local date, downloaded bytes per channel (same order as channels) and their sum. */
export interface ChartBucket {
  date: Date;
  down: number[];
  total: number;
}

export interface ChartModel {
  channels: StatsChannel[];
  buckets: ChartBucket[];
  monthly: boolean;
  /** Tallest bucket total = full plot height. */
  max: number;
  sum: number;
}

export const STATS_RANGES: StatsRange[] = ["7d", "30d", "12m"];

/** First channel with a colorIndex in the response is solid, every later owner of it is hatched. */
function withHatch(channels: UsageChannel[]): StatsChannel[] {
  const seen = new Set<number>();
  return channels.map((c) => {
    const hatch = seen.has(c.colorIndex);
    seen.add(c.colorIndex);
    return { ...c, hatch };
  });
}

/** `YYYY-MM-DD` or `YYYY-MM` as a local date; `new Date(iso)` would parse it as UTC and shift the day. */
function localDate(start: string): Date {
  const [y = 0, m = 1, d = 1] = start.split("-").map(Number);
  return new Date(y, m - 1, d);
}

export function chartModel(history: UsageHistory): ChartModel {
  const buckets = history.buckets.map((b) => {
    const down = b.values.map((v) => v.downBytes);
    return { date: localDate(b.start), down, total: down.reduce((a, v) => a + v, 0) };
  });
  const totals = buckets.map((b) => b.total);
  return {
    channels: withHatch(history.channels),
    buckets,
    monthly: history.range === "12m",
    max: Math.max(0, ...totals),
    sum: totals.reduce((a, v) => a + v, 0),
  };
}

export const rangeKey = (range: StatsRange): MessageKey => `stats.range.${range}`;

const AXIS_UNITS: { divisor: number; unit: MessageKey }[] = [
  { divisor: GIB, unit: "unit.GB" },
  { divisor: MIB, unit: "unit.MB" },
  { divisor: KIB, unit: "unit.KB" },
  { divisor: 1, unit: "unit.B" },
];
const NICE_STEPS = [1, 2, 2.5, 5, 10];
const TICK_COUNT = 3;

interface Tick {
  bytes: number;
  value: number;
  unit: MessageKey;
}

/** About three gridlines at a 1 · 2 · 2.5 · 5 × 10ⁿ step, in the largest 1024-based unit the range max reaches. */
export function axisTicks(max: number): Tick[] {
  if (max <= 0) return [];
  const { divisor, unit } = AXIS_UNITS.find((u) => max >= u.divisor) ?? { divisor: 1, unit: "unit.B" };
  const scaled = max / divisor;
  const rough = scaled / TICK_COUNT;
  const pow = 10 ** Math.floor(Math.log10(rough));
  const step = (NICE_STEPS.find((s) => s * pow >= rough) ?? 10) * pow;
  const ticks: Tick[] = [];
  for (let i = 1; i * step <= scaled + 1e-9; i++) {
    ticks.push({ bytes: i * step * divisor, value: i * step, unit });
  }
  return ticks;
}

export const WEEK = 7;

/** 7d labels every day, 30d every 7th day counted back from today (today always), 12m every month. */
export function isLabelled(index: number, count: number, monthly: boolean): boolean {
  return monthly || count <= WEEK || (count - 1 - index) % WEEK === 0;
}
