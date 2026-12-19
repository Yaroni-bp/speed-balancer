// URL checks shared by catching and the context menu. Only http/https/magnet ever reach the host.

export function parseUrl(text: string | undefined): URL | null {
  if (!text) return null;
  try {
    return new URL(text);
  } catch {
    return null;
  }
}

export function isHttpUrl(text: string | undefined): boolean {
  const url = parseUrl(text);
  return url !== null && (url.protocol === "http:" || url.protocol === "https:");
}

export function isMagnet(text: string | undefined): boolean {
  return parseUrl(text)?.protocol === "magnet:";
}

/** Hostname only (no port, path, query or credentials); "" when there is none. */
export function hostOf(text: string | undefined): string {
  return parseUrl(text)?.hostname ?? "";
}

/** Display name for the recent list: the magnet's `dn`, else the last path segment. */
export function nameFromUrl(text: string): string {
  const url = parseUrl(text);
  if (url === null) return "";
  if (url.protocol === "magnet:") return url.searchParams.get("dn") ?? "";
  const last = url.pathname.split("/").filter(Boolean).pop() ?? "";
  try {
    return decodeURIComponent(last);
  } catch {
    return last;
  }
}
