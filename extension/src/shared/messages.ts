// Popup → service worker messages. The worker is the only writer of extension storage.

export type PopupMessage =
  | { type: "popupOpened" }
  | { type: "recheck" }
  | { type: "setCatch"; on: boolean }
  | { type: "clearRecent" }
  | { type: "dismissBanner" };

const SIMPLE_TYPES = new Set(["popupOpened", "recheck", "clearRecent", "dismissBanner"]);

export function isPopupMessage(value: unknown): value is PopupMessage {
  if (typeof value !== "object" || value === null) return false;
  const { type, on } = value as { type?: unknown; on?: unknown };
  if (type === "setCatch") return typeof on === "boolean";
  return typeof type === "string" && SIMPLE_TYPES.has(type);
}

export function sendToWorker(message: PopupMessage): void {
  // No reply is expected; a missing listener (worker restarting) only loses this click.
  chrome.runtime.sendMessage(message).catch(() => undefined);
}
