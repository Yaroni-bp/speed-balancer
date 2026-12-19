// Link context menu "Download with Speed Balancer" (links only; magnet links included, so no targetUrlPatterns).
import { NM_LIMITS } from "../../../contracts/native-messaging.js";
import { t } from "../shared/i18n.js";
import { cookieHeader, storeIdForTab } from "./cookies.js";
import { cleanReferrer, utf8Bytes } from "./fields.js";
import { handOff, reportUnsupported } from "./handoff.js";
import { hostOf, isHttpUrl, isMagnet, parseUrl } from "./url.js";

const MENU_ID = "sb-link";

export function createMenu(): void {
  chrome.contextMenus.removeAll(() => {
    chrome.contextMenus.create({ id: MENU_ID, title: t("ext_menu_link"), contexts: ["link"] });
  });
}

async function sendLink(url: string, pageUrl: string | undefined, tabId: number | undefined): Promise<void> {
  const base = { url, fileName: null, sizeBytes: null, via: "contextMenu" as const };
  if (isMagnet(url)) {
    await handOff({ ...base, referrer: null, cookies: null });
    return;
  }
  const referrer = cleanReferrer(pageUrl);
  const storeId = await storeIdForTab(tabId).catch(() => undefined);
  const cookies = await cookieHeader(url, referrer, storeId).catch(() => null);
  await handOff({ ...base, referrer, cookies });
}

export async function onMenuClick(
  info: chrome.contextMenus.OnClickData,
  tab?: chrome.tabs.Tab,
): Promise<void> {
  // OnClickData has no incognito flag; without a tab we can't prove the page isn't incognito, so nothing is sent.
  if (info.menuItemId !== MENU_ID || tab === undefined || tab.incognito) return;
  const url = info.linkUrl ?? "";
  const pageUrl = info.frameUrl ?? info.pageUrl;
  const sendable = (isHttpUrl(url) || isMagnet(url)) && utf8Bytes(url) <= NM_LIMITS.urlBytes;
  if (!sendable) {
    await reportUnsupported(parseUrl(url)?.protocol ?? "", hostOf(pageUrl));
    return;
  }
  await sendLink(url, pageUrl, tab.id);
}
