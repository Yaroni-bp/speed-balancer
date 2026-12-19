// Minimal ICU MessageFormat subset used by the copy tables: {name} and
// {n, plural, =0 {…} one {…} few {…} many {…} other {…}} with # = the formatted number.
export type MessageParams = Record<string, string | number>;

interface Formatters {
  number: Intl.NumberFormat;
  plural: Intl.PluralRules;
}

const cache = new Map<string, Formatters>();

function formatters(locale: string): Formatters {
  let f = cache.get(locale);
  if (!f) {
    f = { number: new Intl.NumberFormat(locale), plural: new Intl.PluralRules(locale) };
    cache.set(locale, f);
  }
  return f;
}

/** Index of the "}" closing the "{" at `open`, or -1. */
function matchBrace(text: string, open: number): number {
  let depth = 0;
  for (let i = open; i < text.length; i++) {
    if (text[i] === "{") depth++;
    else if (text[i] === "}" && --depth === 0) return i;
  }
  return -1;
}

/** Parses `one {…} few {…} other {…}` into a selector → branch map. */
function parseBranches(body: string): Map<string, string> {
  const branches = new Map<string, string>();
  let i = 0;
  while (i < body.length) {
    const open = body.indexOf("{", i);
    if (open < 0) break;
    const close = matchBrace(body, open);
    if (close < 0) break;
    branches.set(body.slice(i, open).trim(), body.slice(open + 1, close));
    i = close + 1;
  }
  return branches;
}

function formatValue(value: string | number, f: Formatters): string {
  return typeof value === "number" ? f.number.format(value) : value;
}

function formatPlural(
  name: string,
  body: string,
  params: MessageParams,
  f: Formatters,
  locale: string,
): string {
  const n = Number(params[name] ?? 0);
  const branches = parseBranches(body);
  const branch = branches.get(`=${n}`) ?? branches.get(f.plural.select(n)) ?? branches.get("other") ?? "";
  return formatMessage(branch.replaceAll("#", f.number.format(n)), params, locale);
}

function formatArgument(arg: string, params: MessageParams, f: Formatters, locale: string): string {
  const [name = "", type, ...rest] = arg.split(",");
  const key = name.trim();
  if (type?.trim() === "plural") return formatPlural(key, rest.join(","), params, f, locale);
  const value = params[key];
  // A missing value renders nothing instead of a raw "{name}" (e.g. an AppError without params).
  return value === undefined ? "" : formatValue(value, f);
}

export function formatMessage(template: string, params: MessageParams, locale: string): string {
  const f = formatters(locale);
  let out = "";
  let i = 0;
  while (i < template.length) {
    const open = template.indexOf("{", i);
    const close = open < 0 ? -1 : matchBrace(template, open);
    if (close < 0) return out + template.slice(i);
    out += template.slice(i, open) + formatArgument(template.slice(open + 1, close), params, f, locale);
    i = close + 1;
  }
  return out;
}
