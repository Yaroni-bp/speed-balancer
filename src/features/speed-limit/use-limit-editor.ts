import type { AppError } from "@contracts";
import { useState } from "react";
import { type Translator, useT } from "@/shared/i18n";
import { useSaveCommand } from "@/shared/lib/use-save-command";
import { formatLimit, type LimitChange, type LimitErrorKind, limitInputText, parseLimit } from "./model";

/** The limit in force: `bytesPerSec` null = no value stored yet (a channel that never had a limit). */
interface StoredLimit {
  enabled: boolean;
  bytesPerSec: number | null;
}

export interface LimitEditor {
  /** Switch position: on when stored on, or switched on and still waiting for a valid value. */
  enabled: boolean;
  text: string;
  invalid: boolean;
  /** Translated error (client check or core answer), null when none. */
  error: string | null;
  pending: boolean;
  saved: boolean;
  edit: (text: string | null) => void;
  /** Enter / blur: a valid changed value is saved; an invalid one shows its error and is not sent. */
  commit: () => void;
  /** Esc in the field: back to the value in force. */
  revert: () => void;
  toggle: (on: boolean) => void;
  /**
   * The popover closes. Outside click: a valid draft is still applied (blur may not fire on unmount).
   * Esc (`applyDraft` false): the draft is dropped. Either way the local state resets.
   */
  close: (applyDraft: boolean) => void;
}

function errorMessage(
  kind: LimitErrorKind | null,
  serverError: AppError | null,
  inForce: number | null,
  { t, errorText, lang }: Translator,
): string | null {
  const current = inForce === null ? null : formatLimit(inForce, lang);
  // Core `invalid_input` on the limit reads like the client range check (design/screens/iter-3 README).
  const shown = kind ?? (serverError?.code === "invalid_input" ? "range" : null);
  if (shown === null) return serverError ? errorText(serverError) : null;
  if (shown === "rangeOff" || current === null) return t("limit.err.rangeOff");
  return t(shown === "range" ? "limit.err.range" : "limit.err.format", { current });
}

/** A typed value worth sending: valid and different from what is already in force. */
function changedValue(text: string | null, stored: StoredLimit): number | null {
  if (text === null) return null;
  const parsed = parseLimit(text);
  if (!parsed.ok) return null;
  return stored.enabled && parsed.bytesPerSec === stored.bytesPerSec ? null : parsed.bytesPerSec;
}

/**
 * Draft + switch logic shared by every limit control (status bar, Settings row, T059 channel popover).
 * `send` hands the core's answer to the store, so the saved value is never a local copy.
 */
export function useLimitEditor(
  stored: StoredLimit,
  send: (change: LimitChange) => Promise<void>,
): LimitEditor {
  const tr = useT();
  const { save, pending, saved, error: serverError } = useSaveCommand(send);
  const { draft, failed, armed, setFailed, edit, arm, reset } = useDraft();
  const enabled = stored.enabled || armed;
  const text = draft ?? (stored.bytesPerSec === null ? "" : limitInputText(stored.bytesPerSec, tr.lang));

  // The draft stays on screen until the core answers; a failure then falls back to the value in force.
  const apply = async (bytesPerSec: number) => {
    await save({ enabled: true, bytesPerSec });
    reset();
  };
  const commit = () => {
    if (draft === null || pending || !enabled) return;
    const parsed = parseLimit(draft);
    const next = changedValue(draft, stored);
    if (!parsed.ok) setFailed(stored.enabled ? parsed.kind : "rangeOff");
    else if (next === null) reset();
    else void apply(next);
  };
  const toggle = (on: boolean) => {
    const parsed = parseLimit(text);
    if (!on) reset();
    if (!on && stored.enabled) void save({ enabled: false });
    if (on && parsed.ok) void apply(parsed.bytesPerSec);
    if (on && !parsed.ok) arm();
  };
  const close = (applyDraft: boolean) => {
    const next = applyDraft && enabled ? changedValue(draft, stored) : null;
    reset();
    if (next !== null) void save({ enabled: true, bytesPerSec: next });
  };

  const inForce = stored.enabled ? stored.bytesPerSec : null;
  return {
    enabled,
    text,
    pending,
    saved,
    edit,
    commit,
    toggle,
    close,
    invalid: failed !== null || serverError?.code === "invalid_input",
    error: errorMessage(failed, serverError, inForce, tr),
    revert: () => edit(null),
  };
}

/** Local, unsaved part: the text being typed, its client error, and "switched on, no valid value yet". */
function useDraft() {
  const [draft, setDraft] = useState<string | null>(null);
  const [failed, setFailed] = useState<LimitErrorKind | null>(null);
  const [armed, setArmed] = useState(false);
  return {
    draft,
    failed,
    armed,
    setFailed,
    edit: (next: string | null) => {
      setDraft(next);
      setFailed(null);
    },
    arm: () => {
      setArmed(true);
      setFailed("rangeOff");
    },
    reset: () => {
      setDraft(null);
      setFailed(null);
      setArmed(false);
    },
  };
}
