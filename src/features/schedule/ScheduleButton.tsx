import { CalendarClock } from "lucide-react";
import { Popover } from "radix-ui";
import { type Translator, useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { useScheduleStatus, useSettings } from "@/shared/store";
import { Button } from "@/shared/ui/button";
import { POPOVER } from "@/shared/ui/classes";
import { SimpleTooltip } from "@/shared/ui/tooltip";
import { type ScheduleView, scheduleView } from "./model";
import { ScheduleForm } from "./ScheduleForm";

/** "старт о 01:00" / "до 07:00"; null while the schedule is off. */
function valueText(view: ScheduleView, t: Translator["t"]): string | null {
  if (view.kind === "off") return null;
  return t(view.kind === "next" ? "schedule.btn.next" : "schedule.btn.until", { time: view.time });
}

/** Visible value: below 1200 px the next start shows the time alone; the full text stays in the tooltip (R1). */
function ValueText({ view, value }: { view: ScheduleView; value: string }) {
  const cls = "tabular font-normal text-text-2";
  if (view.kind !== "next") return <span className={cls}>{value}</span>;
  return (
    <>
      <span className={cn(cls, "max-[1199px]:hidden")}>{value}</span>
      <span className={cn(cls, "min-[1200px]:hidden")}>{view.time}</span>
    </>
  );
}

/**
 * Toolbar Розклад button + popover (DESIGN §3, L02). Neutral text, never ember. Below 1200 px the label goes
 * screen-reader only and the value shrinks to the time. Radix gives Esc / outside-click close and focus return.
 */
export function ScheduleButton() {
  const { t } = useT();
  const settings = useSettings();
  const view = scheduleView(settings?.schedule, useScheduleStatus());
  const value = valueText(view, t);
  const label = t("schedule.btn.aria", { state: value ?? t("schedule.btn.off") });
  return (
    <Popover.Root>
      <SimpleTooltip content={label}>
        <Popover.Trigger asChild>
          <Button
            variant="ghost"
            size="sm"
            disabled={!settings}
            aria-label={label}
            className={cn(
              "mb-2 gap-1.5 font-medium data-[state=open]:bg-hover-strong data-[state=open]:text-text",
              value && "text-text",
            )}
          >
            <CalendarClock aria-hidden strokeWidth={1.6} />
            <span className="max-[1199px]:sr-only">{t("schedule.button")}</span>
            {value ? (
              <>
                <span aria-hidden className="text-text-3 max-[1199px]:hidden">
                  ·
                </span>
                <ValueText view={view} value={value} />
              </>
            ) : null}
          </Button>
        </Popover.Trigger>
      </SimpleTooltip>
      <Popover.Portal>
        <Popover.Content
          align="end"
          sideOffset={6}
          collisionPadding={8}
          aria-label={t("schedule.title")}
          className={POPOVER}
        >
          {settings ? <ScheduleForm stored={settings.schedule} /> : null}
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}
