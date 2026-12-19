import type { SessionMode, SessionState } from "@contracts";
import { LoaderCircle, Play, RotateCw, Square } from "lucide-react";
import { useT } from "@/shared/i18n";
import { Button } from "@/shared/ui/button";
import { SimpleTooltip } from "@/shared/ui/tooltip";

interface SessionButtonProps {
  state: SessionState;
  mode: SessionMode;
  /** An error banner is shown: Start reads "Спробувати ще раз". */
  retry: boolean;
  /** System-wide start waits for `network_restore` (P1-5). */
  restoreBlocked: boolean;
  onStart: () => void;
  onStop: () => void;
}

const SPIN = <LoaderCircle aria-hidden className="spin" strokeWidth={1.6} />;

function BusyButton({ state, mode }: { state: "starting" | "stopping"; mode: SessionMode }) {
  const { t } = useT();
  const starting = state === "starting";
  // App-only starts instantly; only System-wide waits for the Windows prompt.
  const hint = starting ? mode === "systemWide" && t("session.startingHint") : t("session.stoppingHint");
  return (
    <>
      <Button variant={starting ? "session" : "secondary"} size="lg" disabled aria-busy="true">
        {SPIN}
        {starting ? t("session.starting") : t("session.stopping")}
      </Button>
      {hint ? (
        <p role="status" className="m-0 text-sm text-text-2">
          {hint}
        </p>
      ) : null}
    </>
  );
}

/** Start / Stop for every session state (DESIGN §3 Button – session). */
export function SessionButton({ state, mode, retry, restoreBlocked, onStart, onStop }: SessionButtonProps) {
  const { t } = useT();
  if (state === "starting" || state === "stopping") return <BusyButton state={state} mode={mode} />;
  if (state === "active" || state === "paused") {
    return (
      <Button size="lg" onClick={onStop}>
        <Square aria-hidden strokeWidth={1.6} />
        {t("session.stop")}
      </Button>
    );
  }
  const content = (
    <>
      {retry ? <RotateCw aria-hidden strokeWidth={1.6} /> : <Play aria-hidden strokeWidth={1.6} />}
      {retry ? t("session.retry") : t("session.start")}
    </>
  );
  if (!restoreBlocked) {
    return (
      <Button variant="session" size="lg" onClick={onStart}>
        {content}
      </Button>
    );
  }
  // aria-disabled (not disabled) keeps it focusable so the reason tooltip is reachable by keyboard.
  return (
    <SimpleTooltip content={t("session.restoreFirst")}>
      <Button variant="session" size="lg" aria-disabled="true">
        {content}
      </Button>
    </SimpleTooltip>
  );
}
