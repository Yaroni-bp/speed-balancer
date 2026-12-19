import type { AppError, Categories, CategoryId, CategoryRejectReason, DownloadSummary } from "@contracts";
import { AppWindow, Archive, File, FileText, Film, Image, type LucideIcon, Music } from "lucide-react";
import { type DownloadTab, inTab } from "@/features/downloads/model";
import { nameMatches, normalizeQuery } from "@/features/downloads/search/filter";
import type { MessageKey, Translator } from "@/shared/i18n";

/** Fixed table order (ARCH §16.6): menus, editor rows and validation all follow it. */
export const CATEGORY_IDS: readonly CategoryId[] = [
  "video",
  "audio",
  "images",
  "documents",
  "archives",
  "programs",
  "other",
];

export const CATEGORY_LABEL: Record<CategoryId, MessageKey> = {
  video: "cat.video",
  audio: "cat.audio",
  images: "cat.images",
  documents: "cat.documents",
  archives: "cat.archives",
  programs: "cat.programs",
  other: "cat.other",
};

export const CATEGORY_ICON: Record<CategoryId, LucideIcon> = {
  video: Film,
  audio: Music,
  images: Image,
  documents: FileText,
  archives: Archive,
  programs: AppWindow,
  other: File,
};

// English and never translated: a language switch must not move folders (ARCH §16.6 table).
const FOLDER_NAME: Record<CategoryId, string> = {
  video: "Video",
  audio: "Audio",
  images: "Images",
  documents: "Documents",
  archives: "Archives",
  programs: "Programs",
  other: "Other",
};

const TRAILING_SEPARATOR = /[\\/]$/;

/** Same join as the core's `category_dir`: one trailing separator trimmed, then `\<Folder>`. */
export const defaultCategoryDir = (downloadDir: string, id: CategoryId): string =>
  `${downloadDir.replace(TRAILING_SEPARATOR, "")}\\${FOLDER_NAME[id]}`;

export type CategoryCounts = Record<"all" | CategoryId, number>;

/** Menu counts: rows of the current tab that match the search, per category (the category filter itself is ignored). */
export function categoryCounts(
  rows: readonly DownloadSummary[],
  tab: DownloadTab,
  query: string,
): CategoryCounts {
  const counts: CategoryCounts = {
    all: 0,
    video: 0,
    audio: 0,
    images: 0,
    documents: 0,
    archives: 0,
    programs: 0,
    other: 0,
  };
  const needle = normalizeQuery(query);
  for (const d of rows) {
    if (!inTab(tab, d) || !nameMatches(d, needle)) continue;
    counts.all++;
    counts[d.category]++;
  }
  return counts;
}

// ---------- extension lists (mirror of sb_core::category::validate, so most errors never reach the core) ----------

const EXT_RULE = /^[a-z0-9]{1,10}$/;
const MAX_EXTENSIONS = 100;
const LEADING_DOT = /^\./;

/** One leading "." stripped, ASCII-only lowercase (non-ASCII letters stay and fail the rule). */
function normalizeExt(raw: string): string | null {
  const ext = raw.replace(LEADING_DOT, "").replace(/[A-Z]/g, (c) => c.toLowerCase());
  return EXT_RULE.test(ext) ? ext : null;
}

export type ExtError =
  | { kind: "empty" }
  | { kind: "tooMany" }
  | { kind: "invalid"; ext: string }
  | { kind: "duplicate"; ext: string; holder: CategoryId };

type ExtParse = { ok: true; list: string[] } | { ok: false; error: ExtError };

function holderOf(ext: string, id: CategoryId, items: Categories["items"]): CategoryId | null {
  return CATEGORY_IDS.find((other) => other !== id && items[other].extensions.includes(ext)) ?? null;
}

/** The comma list typed for category `id`, checked against every other category's saved list. */
export function parseExtensions(text: string, id: CategoryId, items: Categories["items"]): ExtParse {
  if (text.trim() === "") return { ok: true, list: [] };
  const entries = text.split(",").map((entry) => entry.trim());
  if (entries.length > MAX_EXTENSIONS) return { ok: false, error: { kind: "tooMany" } };
  const list: string[] = [];
  for (const entry of entries) {
    if (entry === "") return { ok: false, error: { kind: "empty" } };
    const ext = normalizeExt(entry);
    if (ext === null) return { ok: false, error: { kind: "invalid", ext: entry } };
    const holder = list.includes(ext) ? id : holderOf(ext, id, items);
    if (holder) return { ok: false, error: { kind: "duplicate", ext, holder } };
    list.push(ext);
  }
  return { ok: true, list };
}

export const sameList = (a: readonly string[], b: readonly string[]): boolean =>
  a.length === b.length && a.every((ext, i) => ext === b[i]);

/** Inline text of a local extension error. */
export function extErrorText(t: Translator["t"], error: ExtError): string {
  if (error.kind === "empty") return t("sortType.err.empty");
  if (error.kind === "tooMany") return t("sortType.err.tooMany");
  if (error.kind === "invalid") return t("sortType.err.invalid", { ext: error.ext });
  return t("sortType.err.duplicate", { ext: error.ext, cat: t(CATEGORY_LABEL[error.holder]) });
}

const REASONS: readonly CategoryRejectReason[] = [
  "invalid_extension",
  "duplicate",
  "too_many",
  "invalid_folder",
];
const isReason = (value: unknown): value is CategoryRejectReason =>
  typeof value === "string" && (REASONS as readonly unknown[]).includes(value);
export const isCategoryId = (value: unknown): value is CategoryId =>
  typeof value === "string" && (CATEGORY_IDS as readonly unknown[]).includes(value);

/** A core rejection of the categories saved while editing `id`, as the same local error shape; null = not ours. */
export function rejectToExtError(
  error: AppError,
  id: CategoryId,
  entries: readonly string[],
): ExtError | null {
  const { reason, category, otherCategory, index, extension } = error.params ?? {};
  if (error.code !== "invalid_input" || error.params?.field !== "categories" || !isReason(reason))
    return null;
  if (reason === "too_many") return { kind: "tooMany" };
  if (reason === "invalid_extension") {
    const ext = typeof index === "number" && category === id ? entries[index] : undefined;
    return { kind: "invalid", ext: ext ?? "" };
  }
  if (reason !== "duplicate" || typeof extension !== "string") return null;
  // The core reports the later of the pair (fixed order): name whichever one isn't the row being edited.
  const holder = category === id ? otherCategory : category;
  return { kind: "duplicate", ext: extension, holder: isCategoryId(holder) ? holder : id };
}

/** `invalid_folder` from the core: the picked override isn't a local drive path (UNC, device, relative). */
export const isFolderReject = (error: AppError): boolean =>
  error.code === "invalid_input" &&
  error.params?.field === "categories" &&
  error.params.reason === "invalid_folder";
