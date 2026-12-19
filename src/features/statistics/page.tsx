import type { StatsRange, UsageHistory } from "@contracts";
import { ArrowRight, ChartColumn, RotateCcw, Trash2 } from "lucide-react";
import { type KeyboardEvent, useMemo, useState } from "react";
import { routeHref } from "@/app/router";
import { Page, PageHeader } from "@/shared/components/Page";
import { useT } from "@/shared/i18n";
import { formatBytes } from "@/shared/lib/format";
import { Banner } from "@/shared/ui/banner";
import { Button } from "@/shared/ui/button";
import { EmptyState } from "@/shared/ui/empty-state";
import { ICON } from "@/shared/ui/icon";
import { Panel } from "@/shared/ui/panel";
import { Segmented } from "@/shared/ui/segmented";
import { ClearStatsDialog } from "./ClearStatsDialog";
import { type ChartModel, chartModel, rangeKey, STATS_RANGES } from "./model";
import { StatsChart } from "./StatsChart";
import { NotConnected, Swatch } from "./Swatch";
import { TotalsTable } from "./TotalsTable";
import { useStatsHistory } from "./use-stats-history";

const ARROW_STEP: Record<string, number> = { ArrowLeft: -1, ArrowRight: 1 };

/** 7 days / 30 days / 12 months as toggle buttons; ← → also switch and move focus with the pressed one. */
function RangeSwitch({ value, onChange }: { value: StatsRange; onChange: (range: StatsRange) => void }) {
  const { t } = useT();
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    const step = ARROW_STEP[e.key];
    if (!step) return;
    const next = STATS_RANGES.indexOf(value) + step;
    const range = STATS_RANGES[next];
    if (!range) return;
    e.preventDefault();
    onChange(range);
    e.currentTarget.querySelectorAll("button")[next]?.focus();
  };
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: only adds ← → to Segmented's own buttons (its fieldset is the group).
    <div className="w-[300px] max-[999px]:w-[260px]" onKeyDown={onKeyDown}>
      <Segmented
        legend={<span className="sr-only">{t("stats.range.label")}</span>}
        options={STATS_RANGES.map((r) => ({ value: r, label: t(rangeKey(r)) }))}
        value={value}
        onChange={onChange}
        size="sm"
      />
    </div>
  );
}

function Legend({ model }: { model: ChartModel }) {
  const { t } = useT();
  return (
    <ul
      aria-label={t("stats.legend.aria")}
      className="m-0 flex list-none flex-wrap gap-x-4 gap-y-1.5 p-0 text-[12.5px] text-text-2"
    >
      {model.channels.map((channel) => (
        <li key={channel.id} className="inline-flex min-w-0 max-w-[260px] items-center gap-1.5">
          <Swatch channel={channel} />
          <span title={channel.name} className="truncate text-text">
            {channel.name}
          </span>
          {channel.connected ? null : <NotConnected />}
        </li>
      ))}
    </ul>
  );
}

interface ChartPanelProps {
  model: ChartModel;
  range: StatsRange;
  onShowYear: () => void;
}

/** Downloaded per bucket; a range with only zeros explains itself and offers the longest range. */
function ChartPanel({ model, range, onShowYear }: ChartPanelProps) {
  const { t, lang } = useT();
  const meta = t("stats.chart.total", { size: formatBytes(model.sum, lang), range: t(rangeKey(range)) });
  return (
    <Panel title={t("stats.chart.title")} meta={<span className="tabular text-text-2">{meta}</span>}>
      {model.max > 0 ? (
        <div className="flex flex-col gap-3 px-4 pb-3.5">
          <Legend model={model} />
          <StatsChart key={range} model={model} range={range} />
        </div>
      ) : (
        <EmptyState
          icon={ChartColumn}
          title={t("stats.rangeEmpty.title", { range: t(rangeKey(range)) })}
          action={
            range === "12m" ? null : (
              <Button size="sm" onClick={onShowYear}>
                {t("stats.rangeEmpty.action")}
              </Button>
            )
          }
        >
          {t("stats.rangeEmpty.body")}
        </EmptyState>
      )}
    </Panel>
  );
}

function StatsSkeleton() {
  const { t } = useT();
  return (
    <>
      <p role="status" className="sr-only">
        {t("stats.loading")}
      </p>
      <section
        aria-busy
        className="flex flex-col gap-3 rounded-lg border border-line bg-surface px-4 pt-3.5 pb-4"
      >
        <span className="skeleton h-3.5 w-[84px]" />
        <span className="skeleton h-[240px] w-full rounded-md" />
      </section>
      <section aria-busy className="flex flex-col gap-4 rounded-lg border border-line bg-surface px-4 py-3.5">
        <span className="skeleton h-3.5 w-[150px]" />
        {[58, 44, 36].map((w) => (
          <span key={w} className="flex items-center gap-2.5">
            <span className="skeleton size-2.5" />
            <span className="skeleton h-[11px]" style={{ width: `${w}%` }} />
            <span className="skeleton ml-auto h-[11px] w-16" />
          </span>
        ))}
      </section>
    </>
  );
}

function PageEmpty() {
  const { t } = useT();
  return (
    <section className="rounded-lg border border-line bg-surface">
      <EmptyState
        icon={ChartColumn}
        title={t("stats.empty.title")}
        action={
          <Button asChild size="sm">
            <a href={routeHref("downloads")} className="no-underline">
              {t("stats.empty.action")}
              <ArrowRight {...ICON} />
            </a>
          </Button>
        }
      >
        {t("stats.empty.body")}
      </EmptyState>
    </section>
  );
}

interface StatsBodyProps {
  data: UsageHistory;
  range: StatsRange;
  onRange: (range: StatsRange) => void;
  onCleared: () => void;
}

/** Chart + totals for a range with data; Clear statistics opens the confirm. */
function StatsBody({ data, range, onRange, onCleared }: StatsBodyProps) {
  const { t } = useT();
  const [confirming, setConfirming] = useState(false);
  const model = useMemo(() => chartModel(data), [data]);
  const clearButton = (
    <Button variant="danger" size="sm" onClick={() => setConfirming(true)}>
      <Trash2 {...ICON} />
      {t("stats.clear")}
    </Button>
  );
  return (
    <>
      <ChartPanel model={model} range={range} onShowYear={() => onRange("12m")} />
      {model.max > 0 ? (
        <TotalsTable channels={model.channels} totals={data.totals} action={clearButton} />
      ) : null}
      {confirming ? (
        <ClearStatsDialog
          onClose={() => setConfirming(false)}
          onCleared={() => {
            setConfirming(false);
            onCleared();
          }}
        />
      ) : null}
    </>
  );
}

/** Статистика (L10, FR-066/067): range switch, stacked daily/monthly chart, totals table, Clear statistics. */
export default function StatisticsPage() {
  const { t } = useT();
  const [range, setRange] = useState<StatsRange>("7d");
  const { data, loading, error, retry, cleared } = useStatsHistory(range);
  const empty = data !== null && data.channels.length === 0;
  const retryButton = (
    <Button size="sm" onClick={retry}>
      <RotateCcw {...ICON} />
      {t("session.retry")}
    </Button>
  );
  return (
    <Page>
      <PageHeader
        title={t("nav.stats")}
        sub={t("stats.sub")}
        actions={empty ? null : <RangeSwitch value={range} onChange={setRange} />}
      />
      {loading ? <StatsSkeleton /> : null}
      {error ? (
        <Banner tone="err" title={t("stats.error.title")} actions={retryButton}>
          {t("stats.error.body")}
        </Banner>
      ) : null}
      {empty ? <PageEmpty /> : null}
      {data && !empty ? <StatsBody data={data} range={range} onRange={setRange} onCleared={cleared} /> : null}
    </Page>
  );
}
