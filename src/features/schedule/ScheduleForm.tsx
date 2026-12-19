import type { Schedule } from "@contracts";
import { CircleAlert, Clock } from "lucide-react";
import { useId, useState } from "react";
import { upcomingWhen } from "@/features/downloads/model";
import { useSaveSetting } from "@/features/settings/use-save-setting";
import { localeOf, useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { useScheduleStatus } from "@/shared/store";
import { ICON } from "@/shared/ui/icon";
import { SavedMark } from "@/shared/ui/saved-mark";
import { SettingSwitch } from "@/shared/ui/switch";
import { ERROR_KEY, hhmm, type ScheduleError, toggleDay, validate, WEEKDAYS } from "./model";
import { TimeField } from "./TimeField";

function InlineError({ id, text }: { id: string; text: string | null }) {
  return (
    <p id={id} role="alert" className={cn("m-0 text-err-text text-sm", !text && "hidden")}>
      {text ? (
        <span className="inline-flex gap-1.5">
          <CircleAlert {...ICON} className="mt-0.5 size-[13px] shrink-0" />
          {text}
        </span>
      ) : null}
    </p>
  );
}

interface FieldsProps {
  shown: Schedule;
  invalid: ScheduleError | null;
  onEdit: (next: Schedule) => void;
}

/** Day chips Пн…Нд and the start / stop pair, each with its own inline error (DES-2 schedule popover). */
function Fields({ shown, invalid, onEdit }: FieldsProps) {
  const { t } = useT();
  const base = useId();
  const daysErr = `${base}-days`;
  const timeErr = `${base}-time`;
  const sameTime = invalid === "sameTime";
  return (
    <>
      <fieldset
        aria-describedby={invalid === "noDays" ? daysErr : undefined}
        className="m-0 flex flex-col gap-1.5 border-0 p-0"
      >
        <legend className="mb-1.5 p-0 font-medium text-sm text-text-2">{t("schedule.days")}</legend>
        <div className="flex gap-1">
          {WEEKDAYS.map(({ day, key }) => (
            <button
              key={day}
              type="button"
              aria-pressed={shown.days.includes(day)}
              onClick={() => onEdit({ ...shown, days: toggleDay(shown.days, day) })}
              className="h-[30px] min-w-0 flex-1 rounded-full border border-line-strong bg-transparent p-0 font-semibold text-sm text-text-2 hover:bg-hover aria-pressed:border-text aria-pressed:bg-text aria-pressed:text-canvas"
            >
              {t(key)}
            </button>
          ))}
        </div>
        <InlineError id={daysErr} text={invalid === "noDays" ? t(ERROR_KEY.noDays) : null} />
      </fieldset>
      <div className="grid grid-cols-2 gap-2.5">
        <TimeField
          label={t("schedule.from")}
          value={shown.startMin}
          invalid={sameTime}
          errorId={timeErr}
          onCommit={(startMin) => onEdit({ ...shown, startMin })}
        />
        <TimeField
          label={t("schedule.to")}
          value={shown.stopMin}
          invalid={sameTime}
          errorId={timeErr}
          onCommit={(stopMin) => onEdit({ ...shown, stopMin })}
        />
      </div>
      <InlineError id={timeErr} text={sameTime ? t(ERROR_KEY.sameTime) : null} />
      {!invalid && shown.stopMin < shown.startMin ? (
        <p className="m-0 text-sm text-text-2">{t("schedule.overnight", { time: hhmm(shown.stopMin) })}</p>
      ) : null}
    </>
  );
}

/** "Наступний старт: сьогодні о 01:00" or "Зараз вікно відкрите — … до 07:00", from the core's ScheduleStatus. */
function StatusLine({ stored }: { stored: Schedule }) {
  const { t, lang } = useT();
  const status = useScheduleStatus();
  let text: string | null = null;
  if (status?.open) text = t("schedule.nowOpen", { time: hhmm(stored.stopMin) });
  else if (status?.nextStartAt != null)
    text = t("schedule.next", { when: upcomingWhen(status.nextStartAt, lang, localeOf(lang)) });
  if (!text) return null;
  return (
    <p className="m-0 flex items-center gap-1.5 rounded-sm bg-hover px-2.5 py-2 text-sm text-text">
      <Clock {...ICON} className="size-3.5 shrink-0 text-text-2" />
      {text}
    </p>
  );
}

/**
 * Popover body. A valid edit saves at once; an invalid one stays a local draft with its inline error and
 * is never sent, so the stored schedule keeps running. The draft lives only while the popover is open.
 */
export function ScheduleForm({ stored }: { stored: Schedule }) {
  const { t, errorText } = useT();
  const ids = useSwitchIds();
  const { save, pending, saved, error } = useSaveSetting();
  const [draft, setDraft] = useState<Schedule | null>(null);
  const shown = draft ?? stored;
  const invalid = draft ? validate(draft) : null;

  // The draft stays on screen until the core answers, so a failure falls back to the stored schedule.
  const edit = async (next: Schedule) => {
    if (pending) return;
    setDraft(next);
    if (validate(next)) return;
    await save({ schedule: next });
    setDraft(null);
  };
  const toggle = (enabled: boolean) => {
    setDraft(null);
    void save({ schedule: { ...stored, enabled } });
  };

  return (
    <div className="flex flex-col gap-3" aria-busy={pending || undefined}>
      <div className="flex items-center gap-2">
        <b id={ids.labelId} className="font-semibold text-[13.5px] text-text">
          {t("schedule.enable")}
        </b>
        <SavedMark show={saved} />
        <span className="flex-1" />
        <SettingSwitch ids={ids} checked={shown.enabled} busy={pending} onChange={toggle} />
      </div>
      <p id={ids.helpId} className="m-0 text-sm text-text-2">
        {t("schedule.enable.help")}
      </p>
      {shown.enabled ? (
        <>
          <Fields shown={shown} invalid={invalid} onEdit={(next) => void edit(next)} />
          {invalid ? null : <StatusLine stored={stored} />}
        </>
      ) : null}
      <InlineError id={ids.errorId} text={error ? errorText(error) : null} />
      <p className="m-0 border-line border-t pt-2.5 text-sm text-text-2">{t("schedule.awake")}</p>
    </div>
  );
}

function useSwitchIds() {
  const base = useId();
  return { labelId: `${base}-l`, helpId: `${base}-h`, errorId: `${base}-e` };
}
