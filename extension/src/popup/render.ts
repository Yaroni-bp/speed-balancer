// Popup sections, each rebuilt from storage state (design/screens/extension/README.md §Popup — layout).
import { t, uiLanguage } from "../shared/i18n.js";
import type { Banner, BannerReason, ItemResult, RecentItem, SessionState } from "../shared/state.js";
import { badge, el, icon, type Kind, midName } from "./dom.js";

const BANNER_NAME_MAX = 36;
const BANNER_NAME_TAIL = 12;

const STATUS: Record<string, { kind: Kind; key: string }> = {
  checking: { kind: "info", key: "checking" },
  connected: { kind: "ok", key: "connected" },
  notRunning: { kind: "neutral", key: "notRunning" },
  notInstalled: { kind: "warn", key: "notInstalled" },
};

const ITEM: Record<ItemResult, [Kind, string]> = {
  sending: ["info", "ext_item_sending"],
  sent: ["ok", "ext_item_sent"],
  inBrowser: ["warn", "ext_item_inBrowser"],
  notSent: ["err", "ext_item_notSent"],
  unsupported: ["warn", "ext_item_notSent"],
};

const ERR_REASONS: ReadonlySet<BannerReason> = new Set(["magnet", "magnetNotFound"]);

const byId = (id: string) => document.getElementById(id) as HTMLElement;
const clock = new Intl.DateTimeFormat(uiLanguage(), { hour: "2-digit", minute: "2-digit" });

/** Paused catching shows "not found" + recheck: a new ping is the only thing that clears the pause. */
function headState(s: SessionState): string {
  if (s.pinging || s.appStatus === "unknown") return "checking";
  return s.catchPaused ? "notInstalled" : s.appStatus;
}

export function renderHead(s: SessionState): void {
  const state = headState(s);
  const { kind, key } = STATUS[state];
  byId("status").replaceChildren(badge(kind, t(`ext_status_${key}`)));
  byId("status-line").textContent = t(`ext_line_${key}`);
  byId("recheck-row").hidden = state !== "notInstalled";
}

export function renderSwitch(on: boolean): void {
  byId("catch").setAttribute("aria-checked", String(on));
  byId("catch-help").textContent = t(on ? "ext_catch_on" : "ext_catch_off");
}

/** In running text a name is cut in the middle to 36 chars and keeps its extension. */
function shortName(name: string): string {
  if (name.length <= BANNER_NAME_MAX) return name;
  return `${name.slice(0, BANNER_NAME_MAX - BANNER_NAME_TAIL - 1)}…${name.slice(-BANNER_NAME_TAIL)}`;
}

function bannerText(banner: Banner): HTMLDivElement {
  const titleKey = banner.reason === "magnetNotFound" ? "magnet" : banner.reason;
  const bodyKey = `ext_fb_${banner.reason}_body`;
  const text = el("div", "b-text");
  const body = banner.name === null ? t(bodyKey) : t(bodyKey, shortName(banner.name));
  text.append(el("b", "", t(`ext_fb_${titleKey}_title`)), body);
  return text;
}

export function renderBanner(banner: Banner | null, onDismiss: () => void): void {
  const slot = byId("banner-slot");
  if (banner === null) {
    slot.replaceChildren();
    return;
  }
  const err = ERR_REASONS.has(banner.reason);
  const node = el("div", `banner ${err ? "err" : "warn"} xp-banner`);
  node.setAttribute("role", err ? "alert" : "status");
  const close = el("button", "icon-btn b-close");
  close.type = "button";
  close.setAttribute("aria-label", t("ext_fb_dismiss"));
  close.title = t("ext_fb_dismiss");
  close.append(icon("x"));
  close.addEventListener("click", onDismiss);
  node.append(icon(err ? "alert" : "warn"), bannerText(banner), close);
  slot.replaceChildren(node);
}

function item(it: RecentItem): HTMLLIElement {
  const [kind, key] = ITEM[it.result];
  const tile = el("span", "xp-tile");
  tile.append(icon(it.magnet ? "magnet" : "file"));
  const meta = el("span", "xp-meta");
  const sep = el("span", "sep", "·");
  sep.setAttribute("aria-hidden", "true");
  meta.append(el("span", "xp-site", it.magnet ? t("ext_recent_magnet") : it.host), sep);
  meta.append(el("span", "num", clock.format(it.at)));
  const text = el("div", "xp-item-text");
  text.append(midName(it.fileName), meta);
  const row = el("li", "xp-item");
  row.append(tile, text, badge(kind, t(key), it.result === "sent" ? t("ext_item_sent_tip") : ""));
  return row;
}

function emptyState(): HTMLDivElement {
  const tile = el("span", "xp-empty-tile");
  tile.append(icon("file-down"));
  const box = el("div", "xp-empty");
  box.append(tile, el("b", "", t("ext_recent_empty")), el("p", "", t("ext_recent_emptyBody")));
  return box;
}

export function renderRecent(recent: RecentItem[], onClear: () => void): void {
  const section = byId("recent");
  const heading = el("h2", "", t("ext_recent"));
  heading.id = "xp-recent-h";
  if (recent.length === 0) {
    section.replaceChildren(heading, emptyState());
    return;
  }
  const head = el("div", "xp-recent-head");
  const clear = el("button", "btn btn-ghost btn-sm", t("ext_recent_clear"));
  clear.type = "button";
  clear.addEventListener("click", onClear);
  head.append(heading, clear);
  const list = el("ul");
  list.append(...recent.map(item));
  section.replaceChildren(head, list, el("p", "xp-privacy", t("ext_recent_privacy")));
}
