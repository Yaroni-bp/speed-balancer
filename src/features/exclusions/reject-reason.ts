import type { AppError, ExclusionRejectReason } from "@contracts";
import type { MessageKey, Translator } from "@/shared/i18n";
import { fileName } from "./use-exclusions";

const REASON_KEY: Record<ExclusionRejectReason, MessageKey> = {
  self: "excl.err.self",
  not_exe: "excl.err.notExe",
  not_local: "excl.err.notLocal",
  too_long: "excl.err.tooLong",
  limit: "excl.err.limit",
  duplicate: "excl.err.duplicate",
};

const isReason = (value: unknown): value is ExclusionRejectReason =>
  typeof value === "string" && Object.hasOwn(REASON_KEY, value);

/** FR-064 inline reason for a rejected add; any other failure falls back to the shared `err.<code>` text. */
export function rejectText({ t, errorText }: Translator, error: AppError, path: string): string {
  const reason = error.params?.reason;
  if (error.code !== "invalid_input" || !isReason(reason)) return errorText(error);
  return t(REASON_KEY[reason], { name: fileName(path) });
}
