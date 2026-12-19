import type { AppError, Balancing, Channel, Session, SessionMode, SessionState } from "@contracts";
import { Shield } from "lucide-react";
import { useEffect, useRef } from "react";
import { ExclusionsEntry } from "@/features/exclusions/ExclusionsEntry";
import { type MessageKey, useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { waitingBackups } from "@/shared/lib/standby";
import { useAppStore, useChannels, useRestoreNeeded } from "@/shared/store";
import { Badge, type BadgeTone } from "@/shared/ui/badge";
import { Banner } from "@/shared/ui/banner";
import { Button } from "@/shared/ui/button";
import { Panel } from "@/shared/ui/panel";
import { Segmented } from "@/shared/ui/segmented";
import { BalancingInfo } from "./BalancingInfo";
import { SessionButton } from "./SessionButton";
import { isIdle, isVpnPending, useSessionActions } from "./use-session-actions";

const STATE_BADGE: Record<SessionState, { tone: BadgeTone; key: MessageKey }> = {
  off: { tone: "neutral", key: "session.badge.off" },
  starting: { tone: "info", key: "session.badge.starting" },
  active: { tone: "ember", key: "session.badge.active" },
  paused: { tone: "warn", key: "session.badge.paused" },
  stopping: { tone: "info", key: "session.badge.stopping" },
  error: { tone: "err", key: "session.badge.error" },
};
const CONFIRM_BADGE = { tone: "warn", key: "session.badge.confirm" } as const;
const USING_BACKUP_BADGE = { tone: "warn", key: "backup.using" } as const;
const STANDBY_BADGE = { tone: "neutral", key: "backup.standby", icon: Shield } as const;

function ModeField({
  mode,
  disabled,
  onChange,
}: {
  mode: SessionMode;
  disabled: boolean;
  onChange: (m: SessionMode) => void;
}) {
  const { t } = useT();
  return (
    <Segmented
      legend={t("session.mode.label")}
      value={mode}
      onChange={onChange}
      disabled={disabled}
      options={[
        { value: "appOnly", label: t("session.mode.appOnly") },
        { value: "systemWide", label: t("session.mode.systemWide") },
      ]}
    />
  );
}

function BalancingField({
  value,
  disabled,
  onChange,
}: {
  value: Balancing;
  disabled: boolean;
  onChange: (b: Balancing) => void;
}) {
  const { t } = useT();
  return (
    <Segmented
      size="sm"
      legend={
        <>
          {t("session.balancing.label")}
          <BalancingInfo />
        </>
      }
      value={value}
      onChange={onChange}
      disabled={disabled}
      options={[
        { value: "compatible", label: t("session.balancing.compatible") },
        { value: "maxSpeed", label: t("session.balancing.maxSpeed") },
      ]}
    />
  );
}

/** Honest notes (SPEC P1-4): what the chosen mode can and can't do, and the UAC heads-up before a start. */
function Notes({ mode, balancing, state }: { mode: SessionMode; balancing: Balancing; state: SessionState }) {
  const { t } = useT();
  const note = "m-0 text-sm text-text-2 leading-normal";
  if (mode === "appOnly") return <p className={note}>{t("session.note.appOnly")}</p>;
  return (
    <>
      <p className={note}>
        {t("session.note.systemOne")} {balancing === "compatible" ? t("session.note.compatible") : null}
      </p>
      {isIdle(state) ? <p className={note}>{t("session.note.uac")}</p> : null}
    </>
  );
}

function ErrorBanner({ error }: { error: AppError }) {
  const { t, errorText } = useT();
  if (error.code === "elevation_declined") {
    return (
      <Banner compact tone="err" title={t("session.err.elevation.title")}>
        {t("session.err.elevation.body")}
      </Banner>
    );
  }
  if (error.code === "helper_failed" || error.code === "driver_failed") {
    return (
      <Banner compact tone="err" title={t("session.err.helper.title")}>
        {t("session.err.helper.body")}
      </Banner>
    );
  }
  return <Banner compact tone="err" title={errorText(error)} />;
}

function VpnBanner({ onConfirm, onCancel }: { onConfirm: () => void; onCancel: () => void }) {
  const { t } = useT();
  const ref = useRef<HTMLDivElement>(null);
  // Focused on appear: a tray start lands here and the user must decide (DESIGN §4 Overlays).
  useEffect(() => ref.current?.focus(), []);
  return (
    <Banner
      ref={ref}
      compact
      tone="warn"
      title={t("session.vpn.title")}
      actions={
        <>
          <Button size="sm" onClick={onConfirm}>
            {t("session.vpn.confirm")}
          </Button>
          <Button size="sm" variant="ghost" onClick={onCancel}>
            {t("session.vpn.cancel")}
          </Button>
        </>
      }
    >
      {t("session.vpn.body")}
    </Banner>
  );
}

function PausedBanner({ session }: { session: Session }) {
  const { t } = useT();
  const channel = useAppStore(
    (s) => s.channels.find((c) => c.id === session.activeChannelIds[0])?.name ?? "",
  );
  return (
    <Banner compact tone="warn" title={t("session.paused.title")}>
      {t("session.paused.body", { channel })}
    </Banner>
  );
}

/** Main channels down or capped, the backup carries new work (FR-055): warn, never err. */
function UsingBackupBanner({ session }: { session: Session }) {
  const { t } = useT();
  const backup = useAppStore((s) =>
    s.channels
      .filter((c) => c.role === "backup" && session.activeChannelIds.includes(c.id))
      .map((c) => c.name)
      .filter(Boolean)
      .join(", "),
  );
  // No named backup to show ("інтернет іде через."): the param-free variant, like err.no_write_permission.generic.
  const body = backup ? t("backup.using.body", { backup }) : t("backup.using.body.generic");
  return (
    <Banner compact tone="warn" title={t("backup.using.title")}>
      {body}
    </Banner>
  );
}

/** Paused by design (FR-019 CR-2): a calm `hover`-tint note instead of the warn banner (DESIGN iter-3). */
function StandbyNote({ session, waiting }: { session: Session; waiting: readonly Channel[] }) {
  const { t } = useT();
  const main = useAppStore((s) => s.channels.find((c) => c.id === session.activeChannelIds[0])?.name ?? "");
  const backup = waiting.map((c) => c.name).join(", ");
  return (
    <div
      role="status"
      className="flex items-start gap-2.5 rounded-md bg-hover px-3 py-2.5 text-sm text-text-2 leading-normal"
    >
      <Shield aria-hidden className="mt-0.5 size-4 shrink-0 text-text-2" strokeWidth={1.6} />
      <p className="m-0">
        <b className="font-semibold text-text">{t("backup.standby.title")}</b>{" "}
        {t("backup.standby.body", { main, backup })}
      </p>
    </div>
  );
}

function StateBanner({ session, waiting }: { session: Session; waiting: readonly Channel[] }) {
  if (session.usingBackup) return <UsingBackupBanner session={session} />;
  if (waiting.length > 0) return <StandbyNote session={session} waiting={waiting} />;
  return session.state === "paused" ? <PausedBanner session={session} /> : null;
}

type SessionActions = ReturnType<typeof useSessionActions>;

/** VPN question → warn "Потрібне підтвердження"; once dismissed the session reads as off, not failed (DESIGN §1). */
function badgeFor(session: Session, a: SessionActions, standby: boolean) {
  if (a.vpnShown) return CONFIRM_BADGE;
  if (a.state === "error" && isVpnPending(session)) return STATE_BADGE.off;
  if (session.usingBackup) return USING_BACKUP_BADGE;
  // a.state, not session.state: a Stop in flight reads "stopping" before the core answers.
  if (standby && a.state === "paused") return STANDBY_BADGE;
  return STATE_BADGE[a.state];
}

/** The VPN confirm replaces the session button until the user decides (T002 session frames). */
function StartStop({ actions: a, restoreBlocked }: { actions: SessionActions; restoreBlocked: boolean }) {
  if (a.vpnShown) return <VpnBanner onConfirm={() => a.start(true)} onCancel={a.cancelVpn} />;
  return (
    <SessionButton
      state={a.state}
      mode={a.mode}
      retry={a.error !== null}
      restoreBlocked={restoreBlocked}
      onStart={() => a.start(false)}
      onStop={a.stop}
    />
  );
}

function SessionCard({ session }: { session: Session }) {
  const { t } = useT();
  const a = useSessionActions(session);
  const restoreNeeded = useRestoreNeeded();
  const busy = a.state === "starting" || a.state === "stopping";
  const system = a.mode === "systemWide";
  const channels = useChannels();
  const waiting = waitingBackups(session, channels);
  const badge = badgeFor(session, a, waiting.length > 0);
  return (
    <Panel
      title={t("session.title")}
      end={
        <Badge tone={badge.tone} icon={"icon" in badge ? badge.icon : undefined}>
          {t(badge.key)}
        </Badge>
      }
      className={cn(session.state === "active" && "border-t-2 border-t-accent-line")}
    >
      <div className="flex flex-col gap-3.5 px-4 pt-1 pb-4">
        <ModeField mode={a.mode} disabled={!isIdle(a.state)} onChange={a.pickMode} />
        {system ? (
          <BalancingField
            value={session.balancing}
            disabled={busy || a.balancingBusy}
            onChange={(b) => void a.setBalancing(b)}
          />
        ) : null}
        <Notes mode={a.mode} balancing={session.balancing} state={a.state} />
        <StateBanner session={session} waiting={waiting} />
        {a.error ? <ErrorBanner error={a.error} /> : null}
        <StartStop actions={a} restoreBlocked={system && restoreNeeded} />
        <ExclusionsEntry />
      </div>
    </Panel>
  );
}

/** Session panel: mode, balancing (System-wide), honest notes, banners, Start/Stop, exclusions row. */
export function SessionPanel() {
  const session = useAppStore((s) => s.session);
  return session ? <SessionCard session={session} /> : null;
}
