// Cookie header for a handed-off URL (SECURITY R23): unpartitioned cookies of the right store only, and
// SameSite=Strict only when the referrer has the same host, so a cross-site page can't make the app replay them.
import { NM_LIMITS } from "../../../contracts/native-messaging.js";
import { isCookieSafe, utf8Bytes } from "./fields.js";
import { hostOf } from "./url.js";

function strictAllowed(url: string, referrer: string | null): boolean {
  if (referrer === null) return false;
  const host = hostOf(url);
  return host !== "" && hostOf(referrer) === host;
}

/**
 * `storeId`: the tab's store (menu) or a Firefox download's `cookieStoreId`; undefined = the worker's own regular
 * store (Chromium downloads). Private-window items never get here.
 */
export async function cookieHeader(
  url: string,
  referrer: string | null,
  storeId?: string,
): Promise<string | null> {
  const cookies = await chrome.cookies.getAll(storeId === undefined ? { url } : { url, storeId });
  const strictOk = strictAllowed(url, referrer);
  const pairs = cookies
    // Chromium omits partitionKey on unpartitioned cookies; Firefox may report it as null.
    .filter((c) => (c.partitionKey ?? null) === null && (c.sameSite !== "strict" || strictOk))
    .map((c) => `${c.name}=${c.value}`)
    .filter(isCookieSafe);
  if (pairs.length === 0) return null;
  const header = pairs.join("; ");
  return utf8Bytes(header) <= NM_LIMITS.cookiesBytes ? header : null;
}

/** The cookie store that holds the tab, so a link's cookies come from the page's own profile store. */
export async function storeIdForTab(tabId: number | undefined): Promise<string | undefined> {
  if (tabId === undefined || tabId < 0) return undefined;
  const stores = await chrome.cookies.getAllCookieStores();
  return stores.find((s) => s.tabIds.includes(tabId))?.id;
}
