import type { ChannelId, DownloadLive, DownloadSummary } from "@contracts";
import { File, FolderOpen, Info, Magnet, Pause, Play, RotateCcw, RotateCw, Upload } from "lucide-react";
import type { MouseEvent, ReactNode } from "react";
import { useEarliestCapReset } from "@/features/channels/use-earliest-cap-reset";
import { openDetails, useIsDetailsOrigin } from "@/features/download-details/store";
import { useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { Button } from "@/shared/ui/button";
import { ICON } from "@/shared/ui/icon";
import { SpeedValue } from "@/shared/ui/speed-value";
import { SimpleTooltip } from "@/shared/ui/tooltip";
import { canPause, canResume, canRetry, isUploading, progressSegments, shownError } from "./model";
import { RowMenu } from "./RowMenu";
import { type ChannelInfo, RowMeta } from "./RowMeta";
import type { DownloadActions, RowEnv } from "./use-download-actions";

// Names truncate in the middle and keep the extension (DESIGN §2.2).
const NAME_TAIL = 12;
const DASH = "—";

interface Parts {
  d: DownloadSummary;
  live: DownloadLive | undefined;
  channels: ReadonlyMap<ChannelId, ChannelInfo>;
  actions: DownloadActions;
}

interface DownloadRowProps {
  d: DownloadSummary;
  env: RowEnv;
  /** Optional column left of the tile (the list page's selection checkbox). */
  leading?: ReactNode;
}

// The checkbox and action buttons are separate targets (DES-2); everything else on the row opens the drawer.
const OWN_TARGET = "button, a, input, label";

/** Row body click → details; clicks bubbling from portaled menus/tooltips (not inside the row's DOM) are ignored. */
function openOnBodyClick(id: DownloadSummary["id"]) {
  return (e: MouseEvent<HTMLDivElement>) => {
    const target = e.target as Element;
    if (!e.currentTarget.contains(target) || target.closest(OWN_TARGET)) return;
    openDetails(id, e.currentTarget.closest("li"));
  };
}

function MidName({ name }: { name: string }) {
  const split = name.length > NAME_TAIL + 8;
  return (
    <div title={name} className="flex min-w-0 font-medium">
      <span className="min-w-0 truncate">{split ? name.slice(0, -NAME_TAIL) : name}</span>
      {split ? <span className="shrink-0 whitespace-pre">{name.slice(-NAME_TAIL)}</span> : null}
    </div>
  );
}

/** 4 px progress in channel-coloured segments (also the drawer's progress bar). */
export function Progress({ d, live, channels }: Pick<Parts, "d" | "live" | "channels">) {
  return (
    <div
      aria-hidden
      className={cn(
        "mt-2 flex h-1 overflow-hidden rounded-[2px] bg-track",
        d.state === "paused" && "opacity-55",
      )}
    >
      {progressSegments(d, live, channels).map((s) => (
        <i
          key={s.key}
          className="block h-full transition-[width] duration-300 ease-out"
          style={{ width: `${s.width}%`, background: s.colour }}
        />
      ))}
    </div>
  );
}

const NOTE = "m-0 mt-1 flex items-start gap-1.5 text-sm";

const MANUAL_STATES = new Set<DownloadSummary["state"]>(["queued", "downloading"]);

/** One line under the meta: the error, else the state notice (restarted · files changed · metered-only seeding · started manually). */
function Notice({ d }: { d: DownloadSummary }) {
  const { t, errorText } = useT();
  const error = shownError(d);
  if (error) return <p className="m-0 mt-1 text-err-text text-sm">{errorText(error)}</p>;
  if (d.state === "seeding" && d.torrent?.seedPause === "noChannel") {
    return <p className={cn(NOTE, "text-warn-text")}>{t("dl.notice.seedMetered")}</p>;
  }
  if (d.state === "completed" && d.notice === "filesChangedSeedingStopped") {
    return (
      <p className={cn(NOTE, "text-text-2")}>
        <Info {...ICON} className="mt-0.5 size-3.5 shrink-0" />
        {t("dl.notice.filesChanged")}
      </p>
    );
  }
  if (d.state === "waiting" && d.waitReason === "dataCap") return <CapWait />;
  if (d.notice === "remoteChangedRestarted" && d.state !== "completed") return <RemoteChanged />;
  if (!d.startNow || !MANUAL_STATES.has(d.state)) return null;
  return (
    <p className={cn(NOTE, "text-info-text")}>
      <Play {...ICON} className="mt-0.5 size-3.5 shrink-0" />
      {t("dl.startNow.note")}
    </p>
  );
}

/** Muted: the item resumes by itself on the earliest cap reset (DESIGN §3); no date known → no line. */
function CapWait() {
  const { t } = useT();
  const date = useEarliestCapReset();
  if (date === null) return null;
  return (
    <p className={cn(NOTE, "text-text-2")}>
      <Info {...ICON} className="mt-0.5 size-3.5 shrink-0" />
      {t("dl.notice.cap", { date })}
    </p>
  );
}

function RemoteChanged() {
  const { t } = useT();
  return (
    <p className={cn(NOTE, "text-info-text")}>
      <RotateCcw {...ICON} className="mt-0.5 size-3.5 shrink-0" />
      {t("dl.notice.remoteChanged")}
    </p>
  );
}

function Speed({ d, live }: Pick<Parts, "d" | "live">) {
  if (d.state === "completed" || d.state === "error") return null;
  // Only moving items have live numbers; the store keeps the last tick for ~1 s after a pause.
  if (live && d.state === "downloading") return <SpeedValue bps={live.bps} />;
  if (!live || !isUploading(d)) return <span className="text-text-3">{DASH}</span>;
  return (
    <span className="inline-flex items-center gap-1">
      <Upload {...ICON} className="size-3.5 text-text-3" />
      <SpeedValue bps={live.upBps ?? 0} />
    </span>
  );
}

function IconAction({
  label,
  onClick,
  disabled,
  children,
}: {
  label: string;
  onClick: () => void;
  disabled: boolean;
  children: ReactNode;
}) {
  return (
    <SimpleTooltip content={label}>
      <Button variant="ghost" size="icon" aria-label={label} disabled={disabled} onClick={onClick}>
        {children}
      </Button>
    </SimpleTooltip>
  );
}

/** The one primary row action by state (T002): pause · resume · Повторити · Показати в папці. */
function MainAction({ d, actions }: Pick<Parts, "d" | "actions">) {
  const { t } = useT();
  const busy = actions.pending.has(d.id);
  if (canPause(d)) {
    return (
      <IconAction label={t("dl.pause")} disabled={busy} onClick={() => actions.pause(d.id)}>
        <Pause {...ICON} />
      </IconAction>
    );
  }
  if (canResume(d)) {
    return (
      <IconAction label={t("dl.resume")} disabled={busy} onClick={() => actions.resume(d.id)}>
        <Play {...ICON} />
      </IconAction>
    );
  }
  if (canRetry(d)) {
    return (
      <Button size="sm" disabled={busy} onClick={() => actions.retry(d.id)}>
        <RotateCw {...ICON} />
        {t("dl.retry")}
      </Button>
    );
  }
  // A failed seeding check and "потрібен браузер" have no row button (DES-2): the menu keeps folder and remove.
  if (d.state !== "completed" || d.error) return null;
  return (
    <Button variant="ghost" size="sm" disabled={busy} onClick={() => actions.open(d.id, "folder")}>
      <FolderOpen {...ICON} />
      {t("dl.showInFolder")}
    </Button>
  );
}

const HAS_PROGRESS = new Set<DownloadSummary["state"]>(["downloading", "paused", "checking"]);

/** Download row (DESIGN §3): tile · name + meta + notice + channel-coloured progress · speed · actions. */
export function DownloadRow({ d, env, leading }: DownloadRowProps) {
  const { t } = useT();
  const { channels, actions, onRemove } = env;
  const live = env.live.get(d.id);
  const isOrigin = useIsDetailsOrigin(d.id);
  const Kind = d.kind === "torrent" ? Magnet : File;
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions lint/a11y/useKeyWithClickEvents: mouse shortcut; Enter on the focusable <li> and the menu's "Подробиці" are the keyboard paths.
    <div
      onClick={openOnBodyClick(d.id)}
      className={cn(
        "grid cursor-pointer items-center gap-3.5 px-4 py-3",
        leading
          ? "grid-cols-[18px_32px_minmax(0,1fr)_auto_auto]"
          : "grid-cols-[32px_minmax(0,1fr)_auto_auto]",
        isOrigin ? "bg-hover-strong" : "hover:bg-row-hover",
      )}
    >
      {leading}
      <span
        title={t(d.kind === "torrent" ? "dl.kind.torrent" : "dl.kind.http")}
        className="grid size-8 place-items-center rounded-sm bg-raised text-text-2"
      >
        <Kind {...ICON} className="size-4" />
      </span>
      <div className="min-w-0">
        <MidName name={d.name} />
        <RowMeta d={d} live={live} channels={channels} />
        <Notice d={d} />
        {HAS_PROGRESS.has(d.state) ? <Progress d={d} live={live} channels={channels} /> : null}
      </div>
      <div className="tabular min-w-[92px] text-right">
        <Speed d={d} live={live} />
      </div>
      <div className="flex items-center gap-1">
        <MainAction d={d} actions={actions} />
        <RowMenu d={d} actions={actions} onRemove={onRemove} />
      </div>
    </div>
  );
}
