import type { AppError, Channel, DataCap, DataCapSetting } from "@contracts";
import { useState } from "react";
import { type Translator, useT } from "@/shared/i18n";
import { invoke } from "@/shared/ipc";
import { type SaveState, useSaveCommand } from "@/shared/lib/use-save-command";
import { useAppStore } from "@/shared/store";
import {
  type CapUnit,
  capAmountText,
  capUnitOf,
  DEFAULT_RESET_DAY,
  formatCapBytes,
  parseCapAmount,
  parseResetDay,
} from "./cap-model";

type CapField = "amount" | "day";

// Contract `invalid_input` params.field of `channel_set_cap`.
const SERVER_FIELD: Record<string, CapField> = { capBytes: "amount", resetDay: "day" };
const NEW_CAP_UNIT: CapUnit = "GB";

interface Draft {
  amount: string | null;
  unit: CapUnit | null;
  day: string | null;
}
const NO_DRAFT: Draft = { amount: null, unit: null, day: null };

export interface CapEditor {
  /** Switch: on when a cap is stored, or switched on and waiting for a valid amount. */
  enabled: boolean;
  amount: string;
  unit: CapUnit;
  day: string;
  amountError: string | null;
  dayError: string | null;
  /** Any other failure (save or reset), translated. */
  error: string | null;
  pending: boolean;
  saved: boolean;
  /** "Обсяг більший за використане" for 2 s after a raise lifted a reached cap. */
  raised: boolean;
  editAmount: (text: string) => void;
  editDay: (text: string) => void;
  /** A unit change re-reads the amount in the new unit and applies at once. */
  setUnit: (unit: CapUnit) => void;
  /** Enter / blur: a valid changed setting is saved; an invalid field shows its error, nothing is sent. */
  commit: () => void;
  toggle: (on: boolean) => void;
  close: (applyDraft: boolean) => void;
  reset: CapReset;
}

export interface CapReset {
  confirming: boolean;
  ask: () => void;
  cancel: () => void;
  confirm: () => void;
  pending: boolean;
  /** "Лічильник скинуто" for 2 s. */
  done: boolean;
}

type Parsed = { ok: true; setting: DataCapSetting } | { ok: false; field: CapField };

function parseDraft({ amount, unit, day, keptBytes }: CapView): Parsed {
  const capBytes = keptBytes ?? parseCapAmount(amount, unit);
  if (capBytes === null) return { ok: false, field: "amount" };
  const resetDay = parseResetDay(day);
  if (resetDay === null) return { ok: false, field: "day" };
  return { ok: true, setting: { capBytes, resetDay } };
}

const sameSetting = (cap: DataCap | null, s: DataCapSetting) =>
  cap !== null && cap.capBytes === s.capBytes && cap.resetDay === s.resetDay;

function fieldMessages(
  failed: CapField | null,
  server: AppError | null,
  cap: DataCap | null,
  tr: Translator,
) {
  const serverField =
    server?.code === "invalid_input" ? SERVER_FIELD[String(server.params?.field)] : undefined;
  const field = failed ?? serverField ?? null;
  // No cap yet: there is no value in force to name, so the range alone is the message.
  const amountError = cap
    ? tr.t("cap.err.amount", { current: formatCapBytes(cap.capBytes, tr.lang) })
    : tr.t("cap.amount.range");
  return {
    amountError: field === "amount" ? amountError : null,
    dayError: field === "day" ? tr.t("cap.err.day", { current: cap?.resetDay ?? DEFAULT_RESET_DAY }) : null,
    otherError: server && !serverField ? tr.errorText(server) : null,
  };
}

/** Sends one cap command and hands the answer to the store (the shown cap is never a local copy). */
function useCapCommands(channel: Channel) {
  const upsertChannel = useAppStore((s) => s.upsertChannel);
  const [raisedSave, setRaisedSave] = useState(false);
  const setCap = useSaveCommand(async (cap: DataCapSetting | null) => {
    const before = channel.cap;
    upsertChannel(await invoke("channel_set_cap", { id: channel.id, cap }));
    setRaisedSave(Boolean(before?.reached && cap && cap.capBytes > before.usedBytes));
  });
  const resetCap = useSaveCommand(async (_: null) => {
    upsertChannel(await invoke("channel_cap_reset", { id: channel.id }));
  });
  return { setCap, resetCap, raised: setCap.saved && raisedSave };
}

type CapView = Pick<CapEditor, "amount" | "unit" | "day"> & {
  /** Stored bytes while amount and unit are untouched: the shown text is rounded and must not be re-parsed. */
  keptBytes: number | null;
};

/**
 * Local, unsaved part: typed fields (null = the stored value), the client error, "switched on, no valid amount yet".
 * An unreadable cap (`invalid`) is still a cap in force, so the switch is on over an empty form.
 */
function useCapDraft(stored: DataCap | null, invalid: boolean) {
  const { lang } = useT();
  const [draft, setDraft] = useState<Draft>(NO_DRAFT);
  const [failed, setFailed] = useState<CapField | null>(null);
  const [armed, setArmed] = useState(false);
  const storedUnit = stored ? capUnitOf(stored.capBytes) : NEW_CAP_UNIT;
  const view: CapView = {
    amount: draft.amount ?? (stored ? capAmountText(stored.capBytes, storedUnit, lang) : ""),
    unit: draft.unit ?? storedUnit,
    day: draft.day ?? String(stored?.resetDay ?? DEFAULT_RESET_DAY),
    keptBytes: stored && draft.amount === null && draft.unit === null ? stored.capBytes : null,
  };
  return {
    view,
    dirty: draft !== NO_DRAFT,
    failed,
    setFailed,
    enabled: stored !== null || invalid || armed,
    arm: () => setArmed(true),
    edit: (patch: Partial<Draft>) => {
      setDraft((d) => ({ ...d, ...patch }));
      setFailed(null);
    },
    clear: () => {
      setDraft(NO_DRAFT);
      setFailed(null);
      setArmed(false);
    },
  };
}

function useCapReset(resetCap: SaveState<null>): CapReset {
  const [confirming, setConfirming] = useState(false);
  return {
    confirming,
    pending: resetCap.pending,
    done: resetCap.saved,
    ask: () => setConfirming(true),
    cancel: () => setConfirming(false),
    confirm: () => {
      setConfirming(false);
      void resetCap.save(null);
    },
  };
}

/** Changed, valid setting of `view`, or null. */
function changedSetting(view: CapView, stored: DataCap | null): DataCapSetting | null {
  const parsed = parseDraft(view);
  return parsed.ok && !sameSetting(stored, parsed.setting) ? parsed.setting : null;
}

/** Data-cap popover state (FR-057…060): switch, amount + unit, reset day, "Скинути зараз" with an inline confirm. */
export function useCapEditor(channel: Channel): CapEditor {
  const tr = useT();
  const stored = channel.cap;
  const { setCap, resetCap, raised } = useCapCommands(channel);
  const d = useCapDraft(stored, channel.capInvalid);
  const reset = useCapReset(resetCap);
  const apply = async (setting: DataCapSetting) => {
    await setCap.save(setting);
    d.clear();
  };
  // Validates `next` (the view with one field replaced) and saves it when it changed.
  const commitView = (next: CapView) => {
    if (setCap.pending || !d.enabled) return;
    const parsed = parseDraft(next);
    if (!parsed.ok) d.setFailed(parsed.field);
    else if (sameSetting(stored, parsed.setting)) d.clear();
    else void apply(parsed.setting);
  };
  const toggle = (on: boolean) => {
    const parsed = parseDraft(d.view);
    d.clear();
    reset.cancel();
    if (!on && (stored || channel.capInvalid)) void setCap.save(null);
    if (on && parsed.ok) void apply(parsed.setting);
    if (on && !parsed.ok) d.arm();
  };
  const close = (applyDraft: boolean) => {
    const next = applyDraft && d.enabled && d.dirty ? changedSetting(d.view, stored) : null;
    d.clear();
    reset.cancel();
    if (next) void setCap.save(next);
  };
  const messages = fieldMessages(d.failed, setCap.error, stored, tr);
  return {
    amount: d.view.amount,
    unit: d.view.unit,
    day: d.view.day,
    enabled: d.enabled,
    amountError: messages.amountError,
    dayError: messages.dayError,
    error: messages.otherError ?? (resetCap.error ? tr.errorText(resetCap.error) : null),
    pending: setCap.pending,
    saved: setCap.saved,
    raised,
    editAmount: (amount) => d.edit({ amount }),
    editDay: (day) => d.edit({ day }),
    setUnit: (unit) => {
      d.edit({ unit });
      // A unit change re-reads the shown number in the new unit, so the stored bytes are not kept.
      commitView({ ...d.view, unit, keptBytes: null });
    },
    commit: () => {
      if (d.dirty) commitView(d.view);
    },
    toggle,
    close,
    reset,
  };
}
