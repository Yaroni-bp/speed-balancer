// Speed Balancer — browser extension <-> native host contract (browser native messaging). Protocol 1 (CR-2, L01).
// Single source for the extension (`extension/src/`, imports this file) and the host (serde mirror in
// crates/sb-core/src/handoff/, `rename_all = "camelCase"`, `deny_unknown_fields`). Rules: contracts/native-messaging.md.
// Changes only by the architect (CHANGE_REQUEST otherwise).

/** Name registered under <browser>\NativeMessagingHosts and used in chrome.runtime.sendNativeMessage. */
export const NM_HOST_NAME = "com.speedbalancer.host";
export const NM_PROTOCOL = 1;

/** Hard limits, checked by the host before anything else and again by the app (bytes of UTF-8 unless noted). */
export const NM_LIMITS = {
  messageBytes: 65536,
  urlBytes: 8192,
  referrerBytes: 8192,
  cookiesBytes: 32768,
  userAgentBytes: 512,
  fileNameChars: 1024,
} as const;

/** The extension refuses to catch a browser download smaller than this (unknown size is caught), FR-047. */
export const NM_CATCH_MIN_BYTES = 1048576;
/** The extension restarts the download in the browser when no `accepted` reply arrives within this time (FR-047). */
export const NM_REPLY_TIMEOUT_MS = 10000;
/** The host's whole run (start -> reply) never exceeds this, so an `accepted` cannot arrive after the fallback (CR T033). */
export const NM_HOST_BUDGET_MS = 7000;

export type HandoffVia = "download" | "contextMenu";

/** Extension -> host. One message per `sendNativeMessage` call (the browser starts one host process per message). */
export type ExtToHost =
  | { v: 1; type: "ping" }
  | {
      v: 1;
      type: "handoff";
      /** UUID v4 made by the extension; becomes the app's HandoffId. */
      id: string;
      /** http, https or magnet; for a caught download the browser's final URL. */
      url: string;
      /** Browser's suggested file name (display hint only), or null. */
      fileName: string | null;
      /** Browser-reported total size; null when unknown. */
      sizeBytes: number | null;
      /** http/https page URL, or null. The app shows only its host (`HandoffOffer.siteHost`, CR-3). */
      referrer: string | null;
      /** navigator.userAgent of the browser, or null. Unmodified: the app derives `HandoffOffer.sourceBrowser` from it (CR-3). */
      userAgent: string | null;
      /**
       * `Cookie` header value for `url` ("a=1; b=2") from chrome.cookies.getAll({ url }), or null.
       * No CR, LF or NUL. Lives in the app's memory only (FR-051).
       */
      cookies: string | null;
      via: HandoffVia;
    };

export type RefuseReason =
  /** Failed validation (size, schema, scheme, field limits). The browser keeps the download. */
  | "invalid"
  /** More than 10 accepted handoffs in the last 60 s (FR-049). */
  | "rateLimited"
  /** 20 handoffs already wait for the user (FR-049). */
  | "queueFull"
  /** The app could not be reached or started in time. */
  | "appUnavailable";

/** Host -> extension. Exactly one reply per request; the host exits after writing it. */
export type HostToExt =
  /** `running`: the app answered on its pipe. `notRunning`: no app; a ping never starts it. */
  | { v: 1; type: "pong"; app: "running" | "notRunning" }
  | { v: 1; type: "accepted"; id: string }
  | { v: 1; type: "refused"; id: string | null; reason: RefuseReason };
