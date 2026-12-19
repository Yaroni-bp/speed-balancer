import type { Session, SessionState } from "@contracts";
import { LoaderCircle } from "lucide-react";
import { isVpnPending } from "@/features/session/use-session-actions";
import { type MessageKey, useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { isBackupStandby } from "@/shared/lib/standby";
import { useChannels, useSession } from "@/shared/store";
import { SimpleTooltip } from "@/shared/ui/tooltip";
import { navigate } from "./router";

// "standby" is the neutral pill with a green dot: paused by design, nothing is wrong (DESIGN iter-3).
type Tone = "neutral" | "standby" | "ember" | "warn" | "err";

// Ember only while active (DESIGN §1: the colour is the state).
const PILL: Record<SessionState, { key: MessageKey; tone: Tone; busy?: boolean }> = {
  off: { key: "pill.off", tone: "neutral" },
  starting: { key: "pill.starting", tone: "neutral", busy: true },
  active: { key: "pill.active", tone: "ember" },
  paused: { key: "pill.paused", tone: "warn" },
  stopping: { key: "pill.stopping", tone: "neutral", busy: true },
  error: { key: "pill.error", tone: "err" },
};

// Backup carries the traffic (FR-055): warn, not err — the internet works. Overrides the text in both modes.
const USING_BACKUP: { key: MessageKey; tone: Tone } = { key: "backup.using", tone: "warn" };
const STANDBY: { key: MessageKey; tone: Tone } = { key: "backup.standby", tone: "standby" };

function pillFor(session: Session, standby: boolean): { key: MessageKey; tone: Tone; busy?: boolean } {
  // A pending VPN question is not an error: the pill stays neutral until the user decides.
  if (isVpnPending(session)) return PILL.off;
  if (session.usingBackup) return USING_BACKUP;
  if (standby) return STANDBY;
  return PILL[session.state];
}

const TONE_CLASS: Record<Tone, string> = {
  neutral: "border-line-strong bg-neutral-soft text-text-2",
  standby: "border-line-strong bg-neutral-soft text-text-2",
  ember: "border-accent-line bg-accent-soft text-accent-text",
  warn: "border-transparent bg-warn-soft text-warn-text",
  err: "border-transparent bg-err-soft text-err-text",
};

const DOT_CLASS: Record<Tone, string> = {
  neutral: "bg-text-3",
  standby: "bg-ok",
  ember: "bg-accent",
  warn: "bg-warn",
  err: "bg-err",
};

function PillMark({ tone, busy }: { tone: Tone; busy?: boolean }) {
  if (busy) return <LoaderCircle aria-hidden className="spin size-[13px]" strokeWidth={1.6} />;
  return <span aria-hidden className={cn("size-[7px] rounded-full", DOT_CLASS[tone])} />;
}

function PillButton({ session }: { session: Session }) {
  const { t } = useT();
  const channels = useChannels();
  const pill = pillFor(session, isBackupStandby(session, channels));
  return (
    <SimpleTooltip content={t("pill.tip")}>
      <button
        type="button"
        onClick={() => navigate("overview")}
        className={cn(
          "inline-flex h-[26px] items-center gap-2 whitespace-nowrap rounded-full border px-3 font-semibold text-sm transition-colors duration-150",
          TONE_CLASS[pill.tone],
        )}
      >
        <PillMark tone={pill.tone} busy={pill.busy} />
        <span aria-live="polite">{t(pill.key, { n: session.activeChannelIds.length })}</span>
      </button>
    </SimpleTooltip>
  );
}

/** Title-bar session status on every page; click opens Огляд. */
export function SessionPill() {
  const session = useSession();
  return session ? <PillButton session={session} /> : null;
}
