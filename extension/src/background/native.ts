// One-shot native messaging with the 10 s fallback timer (FR-047). The host itself answers within
// NM_HOST_BUDGET_MS (7 s), so an `accepted` can't arrive after this timer fired.
import {
  type ExtToHost,
  type HostToExt,
  NM_HOST_NAME,
  NM_PROTOCOL,
  NM_REPLY_TIMEOUT_MS,
} from "../../../contracts/native-messaging.js";

/** noReply = timer fired or the reply was not a protocol-1 message; error = the browser couldn't run the host. */
export type NativeOutcome =
  | { kind: "reply"; reply: HostToExt }
  | { kind: "noReply" }
  | { kind: "error"; notFound: boolean };

const REPLY_TYPES = new Set(["pong", "accepted", "refused"]);
// Chromium's lastError texts for a missing registration or an origin the manifest doesn't allow.
const HOST_MISSING = /not found|forbidden/i;

function parseReply(raw: unknown): NativeOutcome {
  if (typeof raw !== "object" || raw === null) return { kind: "noReply" };
  const { v, type } = raw as { v?: unknown; type?: unknown };
  if (v !== NM_PROTOCOL || typeof type !== "string" || !REPLY_TYPES.has(type)) return { kind: "noReply" };
  return { kind: "reply", reply: raw as HostToExt };
}

function errorOutcome(error: unknown): NativeOutcome {
  const message = error instanceof Error ? error.message : String(error);
  return { kind: "error", notFound: HOST_MISSING.test(message) };
}

export async function sendNative(message: ExtToHost): Promise<NativeOutcome> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const timeout = new Promise<NativeOutcome>((resolve) => {
    timer = setTimeout(() => resolve({ kind: "noReply" }), NM_REPLY_TIMEOUT_MS);
  });
  const call = chrome.runtime.sendNativeMessage(NM_HOST_NAME, message).then(parseReply, errorOutcome);
  try {
    return await Promise.race([call, timeout]);
  } finally {
    clearTimeout(timer);
  }
}
