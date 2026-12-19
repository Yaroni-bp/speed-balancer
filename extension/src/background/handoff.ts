// Sends one handoff and settles it: accepted → "Передано"; anything else → the browser downloads it again
// (bypass set first, FR-047), or for a magnet nothing can download it ("Не передано").
import { type ExtToHost, NM_PROTOCOL } from "../../../contracts/native-messaging.js";
import { t } from "../shared/i18n.js";
import type { Banner, BannerReason, ItemResult, SessionState } from "../shared/state.js";
import { browserUserAgent } from "./fields.js";
import { type NativeOutcome, sendNative } from "./native.js";
import { addBypass, putRecent, updateSession, withResult } from "./session.js";
import { hostOf, isMagnet, nameFromUrl } from "./url.js";

/** The handoff message fields the caller supplies; id, protocol and user agent are added here. */
type HandoffInput = Omit<Extract<ExtToHost, { type: "handoff" }>, "v" | "type" | "id" | "userAgent">;

type FailReason = Exclude<BannerReason, "magnet" | "magnetNotFound" | "unsupported">;

function isAccepted(outcome: NativeOutcome, id: string): boolean {
  return outcome.kind === "reply" && outcome.reply.type === "accepted" && outcome.reply.id === id;
}

/** A reply for another id counts as no reply. */
function failReason(outcome: NativeOutcome, id: string): FailReason {
  if (outcome.kind === "error") return outcome.notFound ? "notFound" : "appUnavailable";
  if (outcome.kind !== "reply" || outcome.reply.type !== "refused") return "timeout";
  if (outcome.reply.id !== null && outcome.reply.id !== id) return "timeout";
  return outcome.reply.reason;
}

/** notFound/appUnavailable pause catching until the next pong/running or accepted. */
function failureState(reason: FailReason): Partial<SessionState> {
  if (reason === "notFound") return { catchPaused: true, appStatus: "notInstalled" };
  if (reason === "appUnavailable") return { catchPaused: true, appStatus: "notRunning" };
  return {};
}

function failureBanner(reason: FailReason, name: string, magnet: boolean): Banner {
  if (!magnet) return { reason, name };
  return { reason: reason === "notFound" ? "magnetNotFound" : "magnet", name: null };
}

/** One handoff in flight; `storeId` = the Firefox container store the browser's own retry must stay in. */
interface Sending {
  id: string;
  name: string;
  input: HandoffInput;
  storeId: string | undefined;
}

async function browserTakesOver(url: string, storeId: string | undefined): Promise<boolean> {
  await addBypass(url);
  // Firefox-only option, missing from @types/chrome; Chromium rejects unknown keys, so it is set only when given.
  const options = storeId === undefined ? { url } : { url, cookieStoreId: storeId };
  try {
    await chrome.downloads.download(options as chrome.downloads.DownloadOptions);
    return true;
  } catch {
    return false;
  }
}

async function settleFailure({ id, name, input, storeId }: Sending, reason: FailReason): Promise<void> {
  const magnet = isMagnet(input.url);
  const inBrowser = !magnet && (await browserTakesOver(input.url, storeId));
  const result: ItemResult = inBrowser ? "inBrowser" : "notSent";
  await updateSession((s) => ({
    recent: withResult(s.recent, id, result),
    banner: failureBanner(reason, name, magnet),
    attention: inBrowser ? "warn" : "err",
    ...failureState(reason),
  }));
}

function displayName(input: HandoffInput): string {
  const name = input.fileName ?? nameFromUrl(input.url);
  if (name !== "") return name;
  return isMagnet(input.url) ? t("ext_recent_magnet") : hostOf(input.url);
}

/** `storeId`: a Firefox download's non-default container store, kept by the fallback download (SECURITY R48). */
export async function handOff(input: HandoffInput, storeId?: string): Promise<void> {
  const id = crypto.randomUUID();
  const name = displayName(input);
  const magnet = isMagnet(input.url);
  const host = magnet ? "" : hostOf(input.url);
  await putRecent({ id, fileName: name, host, at: Date.now(), result: "sending", magnet });
  const outcome = await sendNative({
    v: NM_PROTOCOL,
    type: "handoff",
    id,
    ...input,
    userAgent: browserUserAgent(),
  });
  if (!isAccepted(outcome, id)) return settleFailure({ id, name, input, storeId }, failReason(outcome, id));
  await updateSession((s) => ({
    recent: withResult(s.recent, id, "sent"),
    banner: null,
    appStatus: "connected",
    catchPaused: false,
  }));
}

/** A context-menu link with a scheme the app doesn't take: nothing is sent; the scheme is the only name shown. */
export async function reportUnsupported(scheme: string, pageHost: string): Promise<void> {
  const item = { id: crypto.randomUUID(), fileName: scheme, host: pageHost, at: Date.now(), magnet: false };
  await putRecent({ ...item, result: "unsupported" });
  await updateSession(() => ({ banner: { reason: "unsupported", name: null }, attention: "warn" }));
}
