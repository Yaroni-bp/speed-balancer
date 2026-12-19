import { Download } from "lucide-react";
import { countActive, countsAsQueued } from "@/features/downloads/model";
import { ScheduleStatusItem } from "@/features/schedule/ScheduleStatusItem";
import { SpeedLimitStatusItem } from "@/features/speed-limit/SpeedLimitPopover";
import { useT } from "@/shared/i18n";
import { speedParts } from "@/shared/lib/format";
import { useAppStore, useLive } from "@/shared/store";

function useCounts() {
  const active = useAppStore((s) => countActive(s.downloads));
  const queued = useAppStore((s) => s.downloads.filter((d) => countsAsQueued(d.state)).length);
  return { active, queued };
}

function Activity() {
  const { t, lang } = useT();
  const live = useLive();
  const { active, queued } = useCounts();
  const totalBps = live?.totalBps ?? 0;
  if (active === 0 && queued === 0 && totalBps === 0) return <span>{t("status.idle")}</span>;
  const speed = speedParts(totalBps, lang);
  return (
    <>
      <span className="flex items-center gap-1.5">
        <Download aria-hidden className="size-3.5" strokeWidth={1.6} />
        <span className="tabular">{t("status.total", { speed: `${speed.value} ${speed.unit}` })}</span>
      </span>
      <span className="tabular">{t("status.downloads", { active, queued })}</span>
    </>
  );
}

/** 28 px status bar (hidden below 1000 px): total speed, counts, the schedule when on, and the global speed limit (L11). */
export function StatusBar() {
  const { t } = useT();
  return (
    <section
      aria-label={t("status.aria")}
      className="flex h-7 shrink-0 items-center gap-4 border-line border-t bg-chrome px-3.5 text-sm text-text-2 max-[999px]:hidden"
    >
      <Activity />
      <ScheduleStatusItem />
      <span className="flex-1" />
      <SpeedLimitStatusItem />
    </section>
  );
}
