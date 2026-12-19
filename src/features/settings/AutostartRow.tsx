import type { AppError, AutostartSetReq } from "@contracts";
import { ExternalLink, LoaderCircle } from "lucide-react";
import { useEffect, useState } from "react";
import { type Translator, useT } from "@/shared/i18n";
import { invoke, toAppError } from "@/shared/ipc";
import { useSaveCommand } from "@/shared/lib/use-save-command";
import { useAppStore, useAutostart } from "@/shared/store";
import { Banner } from "@/shared/ui/banner";
import { Button } from "@/shared/ui/button";
import { ICON } from "@/shared/ui/icon";
import { SettingSwitch } from "@/shared/ui/switch";
import { SettingRow } from "./SettingRow";

/** Re-reads the registry once the page opens (contract `autostart_get`); the store keeps the answer. */
function useAutostartRefresh(): AppError | null {
  const setAutostart = useAppStore((s) => s.setAutostart);
  const [error, setError] = useState<AppError | null>(null);
  useEffect(() => {
    let live = true;
    invoke("autostart_get")
      .then((next) => live && setAutostart(next))
      .catch((err) => live && setError(toAppError(err)));
    return () => {
      live = false;
    };
  }, [setAutostart]);
  return error;
}

/** A failed write names its direction ("Не вдалося ввімкнути / вимкнути"); other codes use their own text. */
function saveErrorText(error: AppError, enabling: boolean, { t, errorText }: Translator): string {
  if (error.code !== "autostart_failed") return errorText(error);
  return t(enabling ? "settings.autostart.error" : "settings.autostart.errorOff");
}

/** Windows Startup apps turned the entry off (FR-041): we never change that choice, only open the page. */
function BlockedBanner() {
  const { t } = useT();
  const reportError = useAppStore((s) => s.reportError);
  const [opening, setOpening] = useState(false);
  const open = async () => {
    setOpening(true);
    try {
      await invoke("system_open", { target: "startupApps" });
    } catch (err) {
      reportError(toAppError(err));
    } finally {
      setOpening(false);
    }
  };
  return (
    <Banner
      tone="warn"
      compact
      title={t("settings.autostart.blocked")}
      actions={
        <Button size="sm" disabled={opening} aria-busy={opening} onClick={() => void open()}>
          <ExternalLink {...ICON} />
          {t("settings.autostart.openWindows")}
        </Button>
      }
    >
      {t("settings.autostart.blocked.body")}
    </Banner>
  );
}

/** Autostart (L07, DESIGN §3): off · saving (disabled + spinner) · on + "Збережено" · failed (reverts) · blocked. */
export function AutostartRow() {
  const tr = useT();
  const autostart = useAutostart();
  const setAutostart = useAppStore((s) => s.setAutostart);
  const refreshError = useAutostartRefresh();
  // The value being written: shown while saving and naming the direction of a failure.
  const [target, setTarget] = useState(false);
  const { save, pending, saved, error } = useSaveCommand(async (req: AutostartSetReq) =>
    setAutostart(await invoke("autostart_set", req)),
  );
  const change = (enabled: boolean) => {
    setTarget(enabled);
    void save({ enabled });
  };
  const failure = error ? saveErrorText(error, target, tr) : null;
  const blocked = autostart?.enabled === true && autostart.approval === "disabledInWindows";
  return (
    <SettingRow
      label={tr.t("settings.autostart")}
      help={tr.t("settings.autostart.help")}
      saved={saved}
      error={failure ?? (refreshError ? tr.errorText(refreshError) : null)}
      note={blocked ? <BlockedBanner /> : null}
    >
      {(ids) => (
        <div className="flex items-center gap-2">
          {pending ? <LoaderCircle {...ICON} className="spin size-4 text-text-2" /> : null}
          <SettingSwitch
            ids={ids}
            checked={pending ? target : (autostart?.enabled ?? false)}
            disabled={autostart === null}
            busy={pending}
            onChange={change}
          />
        </div>
      )}
    </SettingRow>
  );
}
