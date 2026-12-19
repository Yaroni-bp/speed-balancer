// Handoff fields shaped to pass sb_core::handoff::validate (native-messaging.md §Validation); a field that would
// fail is sent as null instead, so the host never refuses a download over an optional hint.
import { NM_LIMITS } from "../../../contracts/native-messaging.js";
import { isHttpUrl, parseUrl } from "./url.js";

const PRINTABLE_ASCII = /^[ -~]*$/;
const PRINTABLE_ASCII_OR_TAB = /^[ -~\t]*$/;
const CONTROL_OR_BIDI = /[\p{Cc}؜‎‏‪-‮⁦-⁩]/u;
const encoder = new TextEncoder();

export function utf8Bytes(text: string): number {
  return encoder.encode(text).length;
}

export function isCookieSafe(text: string): boolean {
  return PRINTABLE_ASCII_OR_TAB.test(text);
}

/** http/https page URL without userinfo, within the byte limit; otherwise null. */
export function cleanReferrer(text: string | undefined): string | null {
  const url = parseUrl(text);
  if (url === null || !isHttpUrl(text) || url.username !== "" || url.password !== "") return null;
  return utf8Bytes(url.href) <= NM_LIMITS.referrerBytes ? url.href : null;
}

/** The browser's suggested name, basename only; null when it breaks the hint rules. */
export function cleanFileName(path: string | undefined): string | null {
  const name = path?.split(/[\\/]/).pop() ?? "";
  if (name === "" || [...name].length > NM_LIMITS.fileNameChars || CONTROL_OR_BIDI.test(name)) return null;
  return name;
}

export function browserUserAgent(): string | null {
  const ua = navigator.userAgent;
  return utf8Bytes(ua) <= NM_LIMITS.userAgentBytes && PRINTABLE_ASCII.test(ua) ? ua : null;
}
