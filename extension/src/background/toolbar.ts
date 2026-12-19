// Toolbar button per DESIGN.md "Extension toolbar button": grey icon while off or not found, title per state,
// "!" badge after a failed handoff until the popup opens.
import { t } from "../shared/i18n.js";
import {
  type Attention,
  type LocalState,
  readLocal,
  readSession,
  type SessionState,
} from "../shared/state.js";

const ICON_ON = { 16: "/icons/icon-16.png", 32: "/icons/icon-32.png" };
const ICON_OFF = { 16: "/icons/action-off-16.png", 32: "/icons/action-off-32.png" };
// Badge colours are fixed in DESIGN.md (the browser draws the badge outside the token theme).
const BADGE_COLORS = {
  warn: { background: "#C9A400", text: "#171513" },
  err: { background: "#C63A32", text: "#FFFFFF" },
} as const;

/** Keys whose change can alter the button; the worker refreshes only for these. */
export const TOOLBAR_KEYS = ["catchEnabled", "appStatus", "attention"];

function titleKey(local: LocalState, s: SessionState): string {
  if (s.attention !== null) return "ext_action_attention";
  if (s.appStatus === "notInstalled") return "ext_action_notInstalled";
  if (!local.catchEnabled) return "ext_action_off";
  if (s.appStatus === "notRunning") return "ext_action_notRunning";
  if (s.appStatus === "connected") return "ext_action_connected";
  return "ext_name";
}

async function setBadge(attention: Attention): Promise<void> {
  if (attention === null) {
    await chrome.action.setBadgeText({ text: "" });
    return;
  }
  const colors = BADGE_COLORS[attention];
  await chrome.action.setBadgeBackgroundColor({ color: colors.background });
  await chrome.action.setBadgeTextColor({ color: colors.text });
  await chrome.action.setBadgeText({ text: t("ext_action_badge") });
}

export async function refreshToolbar(): Promise<void> {
  const [local, s] = await Promise.all([readLocal(), readSession()]);
  const grey = !local.catchEnabled || s.appStatus === "notInstalled";
  await chrome.action.setIcon({ path: grey ? ICON_OFF : ICON_ON });
  await chrome.action.setTitle({ title: t(titleKey(local, s)) });
  await setBadge(s.attention);
}
