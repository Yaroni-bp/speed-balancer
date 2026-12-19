import type { AppError, ErrorCode, HandoffOffer, Incoming, TorrentSource } from "@contracts";

/** What the add dialog shows: an HTTP link (maybe empty), a torrent source or a browser handoff (L01). */
export type AddRequest =
  | { kind: "http"; url: string }
  | { kind: "torrent"; source: TorrentSource }
  | { kind: "handoff"; offer: HandoffOffer };

const MAGNET_PREFIX = "magnet:";
const TORRENT_EXT = ".torrent";

export const isMagnet = (text: string): boolean => text.trim().toLowerCase().startsWith(MAGNET_PREFIX);
export const isTorrentPath = (path: string): boolean => path.toLowerCase().endsWith(TORRENT_EXT);

/** A pasted, typed or dropped text: magnet → torrent dialog, anything else → HTTP dialog (core validates). */
export function requestForText(text: string): AddRequest {
  const value = text.trim();
  if (isMagnet(value)) return { kind: "torrent", source: { kind: "magnet", uri: value } };
  return { kind: "http", url: value };
}

export function requestForIncoming(item: Incoming): AddRequest {
  if (item.kind === "torrentFile") return { kind: "torrent", source: { kind: "file", path: item.path } };
  return requestForText(item.value);
}

export const torrentFileRequest = (path: string): AddRequest => ({
  kind: "torrent",
  source: { kind: "file", path },
});

/** Network reasons where "Перевірити ще раз" makes sense; invalid_url is fixed by editing the field. */
const RETRYABLE: ReadonlySet<ErrorCode> = new Set<ErrorCode>([
  "probe_timeout",
  "dns_failed",
  "connect_failed",
  "tls_failed",
  "http_status",
  "too_many_redirects",
]);

export const isRetryable = (error: AppError): boolean => RETRYABLE.has(error.code);

/** Last path component of a Windows or POSIX path (the `.torrent` file name in the source line). */
export function baseName(path: string): string {
  const cut = Math.max(path.lastIndexOf("\\"), path.lastIndexOf("/"));
  return path.slice(cut + 1);
}
