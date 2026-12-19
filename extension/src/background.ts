// MV3 background (Chromium service worker / Firefox event page): listeners only, all registered synchronously at
// top level so events wake it. No externally_connectable/onMessageExternal: pages and other extensions can't reach it.
import { onCreated, onDeterminingFilename } from "./background/catch.js";
import { createMenu, onMenuClick } from "./background/menu.js";
import { updateSession } from "./background/session.js";
import { ensurePingAlarm, PING_ALARM, ping } from "./background/status.js";
import { refreshToolbar, TOOLBAR_KEYS } from "./background/toolbar.js";
import { filenameEvent } from "./shared/browser.js";
import { isPopupMessage, type PopupMessage } from "./shared/messages.js";

function wake(): void {
  void ping();
  void ensurePingAlarm();
  void refreshToolbar();
}

async function handlePopup(message: PopupMessage): Promise<void> {
  switch (message.type) {
    case "popupOpened":
      await updateSession(() => ({ attention: null }));
      await ping();
      return;
    case "recheck":
      await ping();
      return;
    case "setCatch":
      await chrome.storage.local.set({ catchEnabled: message.on });
      return;
    case "clearRecent":
      await updateSession(() => ({ recent: [] }));
      return;
    case "dismissBanner":
      await updateSession(() => ({ banner: null }));
      return;
  }
}

chrome.runtime.onInstalled.addListener(() => {
  createMenu();
  wake();
});
chrome.runtime.onStartup.addListener(wake);
chrome.alarms.onAlarm.addListener((alarm) => {
  if (alarm.name === PING_ALARM) void ping();
});
// Exactly one catch listener: both in Chromium would catch twice and break suggest-exactly-once.
const filenameHook = filenameEvent();
if (filenameHook) filenameHook.addListener(onDeterminingFilename);
else chrome.downloads.onCreated.addListener(onCreated);
chrome.contextMenus.onClicked.addListener((info, tab) => void onMenuClick(info, tab));
chrome.runtime.onMessage.addListener((message: unknown, sender) => {
  if (sender.id !== chrome.runtime.id || !isPopupMessage(message)) return;
  void handlePopup(message);
});
chrome.storage.onChanged.addListener((changes) => {
  if (TOOLBAR_KEYS.some((key) => key in changes)) void refreshToolbar();
});
