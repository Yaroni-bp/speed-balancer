import type { AppError, ErrorCode } from "@contracts";
import { useMemo } from "react";
import type { Language } from "@/shared/lib/language";
import { selectLanguage, useAppStore } from "@/shared/store";
import en from "./en.json";
import { formatMessage, type MessageParams } from "./format-message";
import uk from "./uk.json";

export type MessageKey = keyof typeof uk;
export type { Language, MessageParams };

// en.json must carry every uk key: a missing key is a type error here.
const CATALOGUES: Record<Language, Record<MessageKey, string>> = { uk, en };
const LOCALES: Record<Language, string> = { uk: "uk-UA", en: "en-US" };

// Every ErrorCode has copy; key names follow the design copy tables (mostly `err.<code>`;
// the iter-2 codes use the DES-2 keys, autostart_failed the Settings row's error line).
const ERROR_KEYS: Record<ErrorCode, MessageKey> = {
  invalid_input: "err.invalid_input",
  invalid_url: "err.invalid_url",
  invalid_torrent: "err.invalid_torrent",
  not_found: "err.not_found",
  invalid_state: "err.invalid_state",
  already_exists: "err.already_exists",
  probe_timeout: "err.probe_timeout",
  dns_failed: "err.dns_failed",
  connect_failed: "err.connect_failed",
  tls_failed: "err.tls_failed",
  http_status: "err.http_status",
  too_many_redirects: "err.too_many_redirects",
  no_channels: "err.no_channels",
  metadata_cancelled: "err.metadata_cancelled",
  browser_auth_required: "err.needs_browser",
  disk_full: "err.disk_full",
  no_write_permission: "err.no_write_permission",
  file_missing: "err.file_missing",
  files_changed: "err.seed_files_changed",
  elevation_declined: "err.elevation_declined",
  vpn_confirm_required: "err.vpn_confirm_required",
  helper_failed: "err.helper_failed",
  helper_lost: "err.helper_lost",
  driver_failed: "err.driver_failed",
  session_busy: "err.session_busy",
  autostart_failed: "settings.autostart.error",
  internal: "err.internal",
};

export function localeOf(lang: Language): string {
  return LOCALES[lang];
}

// Tidies the gap a missing param leaves ("в папку . Оберіть" → "в папку. Оберіть").
function tidy(text: string): string {
  return text.replace(/ +([.,])(?=\s|$)/g, "$1").replace(/ {2,}/g, " ");
}

export function translate(lang: Language, key: MessageKey, params: MessageParams = {}): string {
  return tidy(formatMessage(CATALOGUES[lang][key], params, LOCALES[lang]));
}

// Copy that names a param reads broken without it ("write to ."); these fall back to a param-less variant.
const PARAM_FREE: Partial<Record<ErrorCode, { param: string; key: MessageKey }>> = {
  no_write_permission: { param: "folder", key: "err.no_write_permission.generic" },
};

/** Text for a failed command or a stored download error. */
export function errorText(lang: Language, error: AppError): string {
  const fallback = PARAM_FREE[error.code];
  const value = fallback ? error.params?.[fallback.param] : null;
  if (fallback && (value === undefined || value === "")) return translate(lang, fallback.key);
  return translate(lang, ERROR_KEYS[error.code] ?? "err.internal", error.params);
}

/** Current UI language: settings once loaded, the OS language before that. */
export function useLanguage(): Language {
  return useAppStore(selectLanguage);
}

export interface Translator {
  lang: Language;
  t: (key: MessageKey, params?: MessageParams) => string;
  errorText: (error: AppError) => string;
}

export function useT(): Translator {
  const lang = useLanguage();
  return useMemo(
    () => ({
      lang,
      t: (key, params) => translate(lang, key, params),
      errorText: (error) => errorText(lang, error),
    }),
    [lang],
  );
}

/** Non-React access (event handlers, store code). */
export function t(key: MessageKey, params?: MessageParams): string {
  return translate(selectLanguage(useAppStore.getState()), key, params);
}
