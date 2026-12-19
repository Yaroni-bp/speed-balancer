import type { AppError, ErrorCode } from "@contracts";

const ERROR_CODES: ReadonlySet<ErrorCode> = new Set<ErrorCode>([
  "invalid_input",
  "invalid_url",
  "invalid_torrent",
  "not_found",
  "invalid_state",
  "already_exists",
  "probe_timeout",
  "dns_failed",
  "connect_failed",
  "tls_failed",
  "http_status",
  "too_many_redirects",
  "no_channels",
  "metadata_cancelled",
  "browser_auth_required",
  "disk_full",
  "no_write_permission",
  "file_missing",
  "files_changed",
  "elevation_declined",
  "vpn_confirm_required",
  "helper_failed",
  "helper_lost",
  "driver_failed",
  "session_busy",
  "autostart_failed",
  "internal",
]);

export const INTERNAL_ERROR: AppError = { code: "internal" };

export function isAppError(value: unknown): value is AppError {
  if (typeof value !== "object" || value === null) return false;
  const code = (value as { code?: unknown }).code;
  return typeof code === "string" && ERROR_CODES.has(code as ErrorCode);
}

/** Anything a command rejects with becomes an AppError; unknown shapes are `internal` (never shown raw). */
export function toAppError(value: unknown): AppError {
  return isAppError(value) ? value : INTERNAL_ERROR;
}
