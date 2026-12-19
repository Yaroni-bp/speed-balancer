import { CalendarClock } from "lucide-react";
import { useT } from "@/shared/i18n";
import { useScheduleStatus, useSettings } from "@/shared/store";
import { scheduleView } from "./model";

/** Status-bar item while the schedule is on: "Розклад: старт 01:00" / "Розклад: до 07:00" (neutral, never ember). */
export function ScheduleStatusItem() {
  const { t } = useT();
  const view = scheduleView(useSettings()?.schedule, useScheduleStatus());
  if (view.kind === "off") return null;
  const text =
    view.kind === "next"
      ? t("status.schedule.next", { when: view.time })
      : t("status.schedule.until", { time: view.time });
  return (
    <span className="flex items-center gap-1.5">
      <CalendarClock aria-hidden className="size-3.5" strokeWidth={1.6} />
      <span className="tabular">{text}</span>
    </span>
  );
}
