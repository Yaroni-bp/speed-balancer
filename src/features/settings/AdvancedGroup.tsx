import type { Settings } from "@contracts";
import { ChevronDown } from "lucide-react";
import { useId, useState } from "react";
import { useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { ICON } from "@/shared/ui/icon";
import { IncomingRow } from "./IncomingRow";
import { LaterRow } from "./LaterRow";
import { SwitchRow } from "./SwitchRow";

function SpeedRows({ settings }: { settings: Settings }) {
  const { t } = useT();
  return (
    <>
      <SwitchRow
        label={t("settings.spread")}
        help={t("settings.spread.help")}
        checked={settings.spreadOverServers}
        toPatch={(spreadOverServers) => ({ spreadOverServers })}
      />
      <SwitchRow
        label={t("settings.autoTune")}
        help={t("settings.autoTune.help")}
        checked={settings.autoTuneConnections}
        toPatch={(autoTuneConnections) => ({ autoTuneConnections })}
      />
      <SwitchRow
        label={t("settings.mirrors")}
        help={t("settings.mirrors.help")}
        checked={settings.useMirrors}
        toPatch={(useMirrors) => ({ useMirrors })}
      />
      <IncomingRow settings={settings} />
      <LaterRow label={t("settings.routerPort")} tip={t("settings.routerPort.tip")} />
    </>
  );
}

/** Розширені (FR-074): speed features, collapsed until asked for. */
export function AdvancedGroup({ settings }: { settings: Settings }) {
  const { t } = useT();
  const bodyId = useId();
  const [open, setOpen] = useState(false);
  return (
    <div>
      <button
        type="button"
        aria-expanded={open}
        aria-controls={bodyId}
        onClick={() => setOpen(!open)}
        className="flex min-h-10 w-full items-center justify-between gap-4 px-4 py-3 text-left font-medium outline-offset-[-2px] hover:bg-hover"
      >
        {t("settings.advanced")}
        <ChevronDown {...ICON} className={cn("size-4 shrink-0 text-text-2", open && "rotate-180")} />
      </button>
      {/* Hidden, not unmounted: a save in flight or its error survives collapsing. */}
      <div id={bodyId} hidden={!open} className="divide-y divide-line border-line border-t">
        <p className="m-0 px-4 py-3 text-sm text-text-2">{t("settings.advanced.help")}</p>
        <SpeedRows settings={settings} />
      </div>
    </div>
  );
}
