// DOM builders: every dynamic value goes in through textContent or attributes, never innerHTML.

const SVG_NS = "http://www.w3.org/2000/svg";
const NAME_TAIL = 12;

export type Kind = "ok" | "warn" | "err" | "info" | "neutral";

const BADGE_ICON: Record<Kind, string | null> = {
  ok: "ok",
  info: "loader",
  warn: "warn",
  err: "alert",
  neutral: null,
};

export function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className = "",
  text = "",
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text) node.textContent = text;
  return node;
}

export function icon(name: string, className = ""): SVGSVGElement {
  const svg = document.createElementNS(SVG_NS, "svg");
  svg.setAttribute("class", `i ${className}`.trim());
  svg.setAttribute("aria-hidden", "true");
  const use = document.createElementNS(SVG_NS, "use");
  use.setAttribute("href", `#i-${name}`);
  svg.append(use);
  return svg;
}

/** Status badge: soft fill + icon + word (info spins: something is in flight). */
export function badge(kind: Kind, text: string, tip = ""): HTMLSpanElement {
  const node = el("span", `badge b-${kind}`);
  const glyph = BADGE_ICON[kind];
  if (glyph) node.append(icon(glyph, kind === "info" ? "spin" : ""));
  node.append(text);
  if (tip) node.title = tip;
  return node;
}

/** File name cut in the middle: the tail (extension) stays visible, the full name is in the tooltip. */
export function midName(name: string): HTMLSpanElement {
  const node = el("span", "dl-name");
  node.title = name;
  if (name.length <= NAME_TAIL + 8) {
    node.append(el("span", "a", name));
    return node;
  }
  node.append(el("span", "a", name.slice(0, -NAME_TAIL)), el("span", "b", name.slice(-NAME_TAIL)));
  return node;
}
