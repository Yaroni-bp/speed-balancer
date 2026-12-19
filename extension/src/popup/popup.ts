// Popup entry: renders from storage, re-renders on storage changes; every action is a message to the worker.
import { filenameEvent } from "../shared/browser.js";
import { t, uiLanguage } from "../shared/i18n.js";
import { sendToWorker } from "../shared/messages.js";
import { readLocal, readSession, type SessionState } from "../shared/state.js";
import { renderBanner, renderHead, renderRecent, renderSwitch } from "./render.js";

const HEAD_KEYS = ["appStatus", "pinging", "catchPaused"];
const ALL_URLS = "<all_urls>";
let catchOn = true;

const dismissBanner = () => sendToWorker({ type: "dismissBanner" });
const clearRecent = () => sendToWorker({ type: "clearRecent" });

function setStaticText(): void {
  document.documentElement.lang = uiLanguage();
  (document.getElementById("xp-catch") as HTMLElement).textContent = t("ext_catch");
  (document.getElementById("recheck") as HTMLElement).append(t("ext_recheck"));
}

/** Firefox may leave `<all_urls>` ungranted (then cookies can't be read); Chromium grants it at install, so no hint. */
async function renderPermHint(): Promise<void> {
  if (filenameEvent() !== undefined) return;
  const granted = await chrome.permissions.contains({ origins: [ALL_URLS] }).catch(() => true);
  const hint = document.getElementById("perm-hint") as HTMLElement;
  (document.getElementById("perm-hint-text") as HTMLElement).textContent = granted ? "" : t("ext_perm_hint");
  hint.hidden = granted;
}

function renderSession(s: SessionState, keys: readonly string[] | null): void {
  const changed = (key: string) => keys === null || keys.includes(key);
  if (HEAD_KEYS.some(changed)) renderHead(s);
  if (changed("banner")) renderBanner(s.banner, dismissBanner);
  if (changed("recent")) renderRecent(s.recent, clearRecent);
}

function bindActions(): void {
  (document.getElementById("catch-row") as HTMLElement).addEventListener("click", () => {
    sendToWorker({ type: "setCatch", on: !catchOn });
  });
  (document.getElementById("recheck") as HTMLElement).addEventListener("click", () => {
    sendToWorker({ type: "recheck" });
  });
  chrome.storage.onChanged.addListener((changes, area) => {
    if (area === "local" && "catchEnabled" in changes) {
      catchOn = changes.catchEnabled.newValue !== false;
      renderSwitch(catchOn);
    }
    if (area === "session") void readSession().then((s) => renderSession(s, Object.keys(changes)));
  });
}

async function init(): Promise<void> {
  setStaticText();
  bindActions();
  const [local, s] = await Promise.all([readLocal(), readSession()]);
  catchOn = local.catchEnabled;
  renderSwitch(catchOn);
  renderSession(s, null);
  void renderPermHint();
  sendToWorker({ type: "popupOpened" });
}

void init();
