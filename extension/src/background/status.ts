// App status via `ping` (startup, popup open, hourly) and the app-not-found pause rule (native-messaging.md).
import { NM_PROTOCOL } from "../../../contracts/native-messaging.js";
import type { SessionState } from "../shared/state.js";
import { type NativeOutcome, sendNative } from "./native.js";
import { updateSession } from "./session.js";

export const PING_ALARM = "sb-ping";
const PING_PERIOD_MIN = 60;

/** pong/running clears the pause; a native error sets it; pong/notRunning leaves it (a handoff starts the app). */
function statusFrom(outcome: NativeOutcome): Partial<SessionState> {
  if (outcome.kind === "error") {
    return { appStatus: outcome.notFound ? "notInstalled" : "notRunning", catchPaused: true };
  }
  if (outcome.kind === "reply" && outcome.reply.type === "pong" && outcome.reply.app === "running") {
    return { appStatus: "connected", catchPaused: false };
  }
  return { appStatus: "notRunning" };
}

export async function ping(): Promise<void> {
  await updateSession(() => ({ pinging: true }));
  const outcome = await sendNative({ v: NM_PROTOCOL, type: "ping" });
  await updateSession(() => ({ pinging: false, ...statusFrom(outcome) }));
}

export async function ensurePingAlarm(): Promise<void> {
  if (await chrome.alarms.get(PING_ALARM)) return;
  await chrome.alarms.create(PING_ALARM, { periodInMinutes: PING_PERIOD_MIN });
}
