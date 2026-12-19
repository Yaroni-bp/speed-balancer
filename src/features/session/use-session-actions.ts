import type { AppError, Balancing, ErrorCode, Session, SessionMode, SessionState } from "@contracts";
import { useState } from "react";
import { invoke, toAppError } from "@/shared/ipc";
import { useAppStore } from "@/shared/store";

/** States where the mode can be chosen and Start is offered. */
const IDLE_STATES: ReadonlySet<SessionState> = new Set<SessionState>(["off", "error"]);
/** Start failures with their own banner inside the panel; anything else goes to the alert stack. */
const PANEL_ERRORS: ReadonlySet<ErrorCode> = new Set<ErrorCode>([
  "elevation_declined",
  "helper_failed",
  "driver_failed",
  "helper_lost",
]);
const VPN_CODE: ErrorCode = "vpn_confirm_required";

type Busy = "start" | "stop" | null;
type VpnPrompt = "ask" | "cancelled" | null;

export const isIdle = (state: SessionState) => IDLE_STATES.has(state);

/** The core stopped a System-wide start to ask about the VPN: a pending question, not a failure. */
export const isVpnPending = (session: Session) => isIdle(session.state) && session.error?.code === VPN_CODE;

function displayState(state: SessionState, busy: Busy): SessionState {
  if (busy === "start" && isIdle(state)) return "starting";
  if (busy === "stop") return "stopping";
  return state;
}

/** Error shown in the panel: the last local start failure, else the one the core keeps in the session. */
function panelError(session: Session, local: AppError | null, mode: SessionMode): AppError | null {
  if (!isIdle(session.state)) return null;
  if (local) return local;
  // A failure of the other mode's start doesn't belong under the newly picked mode.
  if (!session.error || session.error.code === VPN_CODE || session.mode !== mode) return null;
  return session.error;
}

function useBalancing() {
  const setSession = useAppStore((s) => s.setSession);
  const reportError = useAppStore((s) => s.reportError);
  const [balancingBusy, setBusy] = useState(false);
  const setBalancing = async (balancing: Balancing) => {
    setBusy(true);
    try {
      setSession(await invoke("session_set_balancing", { balancing }));
    } catch (err) {
      reportError(toAppError(err));
    } finally {
      setBusy(false);
    }
  };
  return { balancingBusy, setBalancing };
}

/** Runs one start/stop command at a time; `busy` keeps the button in its loading label meanwhile. */
function useStartStop(session: Session, mode: SessionMode) {
  const setSession = useAppStore((s) => s.setSession);
  const reportError = useAppStore((s) => s.reportError);
  const [busy, setBusy] = useState<Busy>(null);
  const [startError, setStartError] = useState<AppError | null>(null);
  const [vpn, setVpn] = useState<VpnPrompt>(null);

  const run = async (kind: Exclude<Busy, null>, call: () => Promise<Session>) => {
    setBusy(kind);
    setStartError(null);
    setVpn(null);
    try {
      setSession(await call());
    } catch (err) {
      const error = toAppError(err);
      if (kind === "start" && error.code === VPN_CODE) setVpn("ask");
      else if (kind === "start" && PANEL_ERRORS.has(error.code)) setStartError(error);
      else reportError(error);
    } finally {
      setBusy(null);
    }
  };

  const start = (confirmVpn: boolean) => {
    // The core also answers vpn_confirm_required; asking first saves a round trip.
    if (mode === "systemWide" && session.vpnActive && !confirmVpn) {
      setVpn("ask");
      return;
    }
    void run("start", () => invoke("session_start", { mode, confirmVpn }));
  };
  const stop = () => void run("stop", () => invoke("session_stop"));
  const reset = () => {
    setStartError(null);
    setVpn(null);
  };
  return { busy, startError, vpn, start, stop, reset, cancelVpn: () => setVpn("cancelled") };
}

/**
 * Session panel actions. Banners derive from the store's session too, so a start from the tray
 * (session:changed) shows the same UAC / helper / VPN messages as a click here.
 */
export function useSessionActions(session: Session) {
  const [picked, setPicked] = useState<SessionMode | null>(null);
  const idle = isIdle(session.state);
  const mode = idle ? (picked ?? session.mode) : session.mode;
  const actions = useStartStop(session, mode);
  const { balancingBusy, setBalancing } = useBalancing();
  const coreAsksVpn = isVpnPending(session);

  return {
    mode,
    state: displayState(session.state, actions.busy),
    error: panelError(session, actions.startError, mode),
    vpnShown: actions.vpn === "ask" || (actions.vpn !== "cancelled" && coreAsksVpn),
    balancingBusy,
    setBalancing,
    start: actions.start,
    stop: actions.stop,
    cancelVpn: actions.cancelVpn,
    pickMode: (next: SessionMode) => {
      setPicked(next);
      actions.reset();
    },
  };
}
