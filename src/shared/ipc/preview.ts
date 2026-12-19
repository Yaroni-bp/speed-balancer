// Browser preview (ARCHITECTURE §13): reads come from contracts/fixtures, every mutation rejects with `internal`.
// Loaded only through a dynamic import behind import.meta.env.DEV, so it never ships.
import type {
  AppError,
  Bootstrap,
  CommandName,
  DownloadDetails,
  DownloadIdReq,
  EventName,
  Events,
  ExcludedApp,
  StatsHistoryReq,
  StatsRange,
  StatsTick,
  UsageHistory,
} from "@contracts";
import bootstrapFixture from "@fixtures/bootstrap.json";
import downloadDetailsFixture from "@fixtures/download-details.json";
import excludedAppsFixture from "@fixtures/excluded-apps.json";
import statsTickFixture from "@fixtures/stats-tick.json";
import usage7dFixture from "@fixtures/usage-history-7d.json";
import usage12mFixture from "@fixtures/usage-history-12m.json";
import usage30dFixture from "@fixtures/usage-history-30d.json";
import usageEmptyFixture from "@fixtures/usage-history-empty.json";
import { blankHistory } from "@/shared/lib/usage-history";
import type { Backend, Unlisten } from "./backend";
import { INTERNAL_ERROR } from "./errors";

// JSON imports widen string literals, so the fixtures are cast to the contract types (contracts/README.md).
const FIXTURE_BOOTSTRAP = bootstrapFixture as unknown as Bootstrap;
const DOWNLOAD_DETAILS = downloadDetailsFixture as unknown as DownloadDetails;
const STATS_TICK = statsTickFixture as unknown as StatsTick;
const EXCLUDED_APPS = excludedAppsFixture as ExcludedApp[];
const FIRST_TICK_DELAY_MS = 1000;
const NOT_FOUND: AppError = { code: "not_found" };
const FIXTURE_VARIANT = new URLSearchParams(window.location.search).get("fixture");
const STANDBY_VARIANT = "standby";
const STATS_EMPTY_VARIANT = "stats-empty";

const USAGE_FILLED: Record<StatsRange, UsageHistory> = {
  "7d": usage7dFixture as unknown as UsageHistory,
  "30d": usage30dFixture as unknown as UsageHistory,
  "12m": usage12mFixture as unknown as UsageHistory,
};
// `?fixture=stats-empty` shows the Statistics empty state (the empty fixture is 7d; other ranges are blanked).
const USAGE_EMPTY: Record<StatsRange, UsageHistory> = {
  "7d": usageEmptyFixture as unknown as UsageHistory,
  "30d": blankHistory(USAGE_FILLED["30d"]),
  "12m": blankHistory(USAGE_FILLED["12m"]),
};
const USAGE = FIXTURE_VARIANT === STATS_EMPTY_VARIANT ? USAGE_EMPTY : USAGE_FILLED;

function statsHistory(req: unknown): Promise<UsageHistory> {
  return Promise.resolve(structuredClone(USAGE[(req as StatsHistoryReq).range]));
}

/** Paused System-wide on one healthy main while the healthy backup waits (FR-019 CR-2, DESIGN "Резерв напоготові"). */
function standbyBootstrap(base: Bootstrap): Bootstrap {
  const main = base.channels.find((c) => c.role === "main" && c.health === "ok");
  // One main only, so the pause is by design; other healthy mains are deselected.
  const channels = base.channels.map((c) =>
    c.role === "main" && c.health === "ok" && c !== main ? { ...c, selected: false } : c,
  );
  const session = {
    ...base.session,
    mode: "systemWide",
    state: "paused",
    usingBackup: false,
    noMainChannel: false,
    activeChannelIds: main ? [main.id] : [],
  } as const;
  return { ...base, channels, session };
}

// `?fixture=standby` in the preview URL shows the backup-standby session for the human check.
const BOOTSTRAP =
  FIXTURE_VARIANT === STANDBY_VARIANT ? standbyBootstrap(FIXTURE_BOOTSTRAP) : FIXTURE_BOOTSTRAP;

/** Only the fixture's item has details; any other id answers like the core does for an unknown one. */
function downloadDetails(req: unknown): Promise<DownloadDetails> {
  const { id } = req as DownloadIdReq;
  return id === DOWNLOAD_DETAILS.id
    ? Promise.resolve(structuredClone(DOWNLOAD_DETAILS))
    : Promise.reject(NOT_FOUND);
}

const READS: Partial<Record<CommandName, (req: unknown) => Promise<unknown>>> = {
  app_bootstrap: () => Promise.resolve(structuredClone(BOOTSTRAP)),
  autostart_get: () => Promise.resolve(structuredClone(BOOTSTRAP.autostart)),
  download_details: downloadDetails,
  exclusions_list: () => Promise.resolve(structuredClone(EXCLUDED_APPS)),
  stats_history: statsHistory,
  // Focus only picks which item's live data rides on the tick; it changes nothing, so the preview accepts it.
  download_focus: () => Promise.resolve(undefined),
};

function previewInvoke(cmd: CommandName, req: unknown): Promise<unknown> {
  const read = READS[cmd];
  return read ? read(req) : Promise.reject(INTERNAL_ERROR);
}

/** One stats tick from the fixture so live numbers have something to show; other events never fire. */
function previewListen<E extends EventName>(event: E, cb: (payload: Events[E]) => void): Promise<Unlisten> {
  if (event !== "stats:tick") return Promise.resolve(() => undefined);
  const timer = window.setTimeout(() => cb(structuredClone(STATS_TICK) as Events[E]), FIRST_TICK_DELAY_MS);
  return Promise.resolve(() => window.clearTimeout(timer));
}

export const previewBackend: Backend = {
  preview: true,
  invoke: previewInvoke,
  listen: previewListen,
};
