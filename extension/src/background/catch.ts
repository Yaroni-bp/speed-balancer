// Catching browser downloads (FR-047). Chromium: every path that leaves the download in the browser calls suggest()
// exactly once; a missed call would stall every download. Firefox (onCreated): the item already runs, nothing to call.
import { NM_CATCH_MIN_BYTES, NM_LIMITS } from "../../../contracts/native-messaging.js";
import { readLocal, readSession } from "../shared/state.js";
import { cookieHeader } from "./cookies.js";
import { cleanFileName, cleanReferrer, utf8Bytes } from "./fields.js";
import { handOff } from "./handoff.js";
import { isBypassed } from "./session.js";
import { isHttpUrl } from "./url.js";

/** Firefox adds the item's cookie store (containers, private windows); Chromium has no such field. */
type Item = chrome.downloads.DownloadItem & { cookieStoreId?: string };
type Leave = () => void;

const PRIVATE_STORE = "firefox-private";
const DEFAULT_STORE = "firefox-default";
const keepRunning: Leave = () => undefined;

function targetUrl(item: Item): string {
  return item.finalUrl || item.url;
}

/** Checks that need no storage: private window (cookies never read), scheme, size, our own fallback downloads. */
function staticSkip(item: Item): boolean {
  const url = targetUrl(item);
  if (item.incognito || item.cookieStoreId === PRIVATE_STORE) return true;
  if (item.byExtensionId === chrome.runtime.id) return true;
  if (!isHttpUrl(url) || utf8Bytes(url) > NM_LIMITS.urlBytes) return true;
  return item.totalBytes > 0 && item.totalBytes < NM_CATCH_MIN_BYTES;
}

/** A Firefox container's store, so the fallback download stays in that container; undefined on Chromium and default. */
function containerStore(item: Item): string | undefined {
  return item.cookieStoreId === DEFAULT_STORE ? undefined : item.cookieStoreId;
}

async function catchAllowed(item: Item): Promise<boolean> {
  const [local, s] = await Promise.all([readLocal(), readSession()]);
  if (!local.catchEnabled || s.catchPaused) return false;
  const now = Date.now();
  return !isBypassed(s.bypass, item.url, now) && !isBypassed(s.bypass, targetUrl(item), now);
}

async function handOffItem(item: Item): Promise<void> {
  const url = targetUrl(item);
  const referrer = cleanReferrer(item.referrer);
  await handOff(
    {
      url,
      fileName: cleanFileName(item.filename),
      sizeBytes: item.totalBytes > 0 ? item.totalBytes : null,
      referrer,
      // The browser item is already cancelled: a cookie read failure must not lose the download.
      cookies: await cookieHeader(url, referrer, item.cookieStoreId).catch(() => null),
      via: "download",
    },
    containerStore(item),
  );
}

/** `leave` keeps the download in the browser: Chromium's suggest(), a no-op for Firefox's running item. */
async function decide(item: Item, leave: Leave): Promise<void> {
  try {
    if (!(await catchAllowed(item))) {
      leave();
      return;
    }
    await chrome.downloads.cancel(item.id);
  } catch {
    leave();
    return;
  }
  await chrome.downloads.erase({ id: item.id }).catch(() => undefined);
  await handOffItem(item);
}

export function onDeterminingFilename(item: Item, suggest: Leave): boolean {
  if (staticSkip(item)) {
    suggest();
    return false;
  }
  void decide(item, suggest);
  return true;
}

/** Firefox path: the same checks, then cancel + erase + handoff of the download that has just started. */
export function onCreated(item: Item): void {
  if (!staticSkip(item)) void decide(item, keepRunning);
}
