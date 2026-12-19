// Extension state: storage.local holds only the switch; everything else lives in storage.session (memory only, FR-051).
import type { RefuseReason } from "../../../contracts/native-messaging.js";

/** Last definite answer from the host; "unknown" until the first ping of this browser session. */
type AppStatus = "unknown" | "connected" | "notRunning" | "notInstalled";
export type ItemResult = "sending" | "sent" | "inBrowser" | "notSent" | "unsupported";
/** A host refusal, or a failure the extension finds itself (no host, no reply, magnet, unsupported link). */
export type BannerReason =
  | RefuseReason
  | "notFound"
  | "timeout"
  | "magnet"
  | "magnetNotFound"
  | "unsupported";
/** Toolbar "!" colour: warn = the browser took the download over, err = nothing downloads. */
export type Attention = "warn" | "err" | null;

/** Never the URL, referrer or cookies: name and site only (native-messaging.md §Extension behaviour). */
export interface RecentItem {
  id: string;
  fileName: string;
  host: string;
  at: number;
  result: ItemResult;
  magnet: boolean;
}

export interface Banner {
  reason: BannerReason;
  name: string | null;
}

export interface SessionState {
  appStatus: AppStatus;
  pinging: boolean;
  catchPaused: boolean;
  recent: RecentItem[];
  banner: Banner | null;
  attention: Attention;
  /** URL → expiry (ms since epoch) of the 60 s bypass set. */
  bypass: Record<string, number>;
}

export interface LocalState {
  catchEnabled: boolean;
}

const SESSION_DEFAULTS: SessionState = {
  appStatus: "unknown",
  pinging: false,
  catchPaused: false,
  recent: [],
  banner: null,
  attention: null,
  bypass: {},
};

const LOCAL_DEFAULTS: LocalState = { catchEnabled: true };

export async function readSession(): Promise<SessionState> {
  return (await chrome.storage.session.get(SESSION_DEFAULTS)) as SessionState;
}

export async function readLocal(): Promise<LocalState> {
  const got = (await chrome.storage.local.get(LOCAL_DEFAULTS)) as LocalState;
  return { catchEnabled: got.catchEnabled !== false };
}
