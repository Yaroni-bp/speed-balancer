import type { AppError, Session } from "@contracts";
import { CircleAlert, CircleCheck, LoaderCircle, Shield } from "lucide-react";
import { useState } from "react";
import { type Translator, useT } from "@/shared/i18n";
import { invoke, toAppError } from "@/shared/ipc";
import { useAppStore, useSession } from "@/shared/store";
import { Button } from "@/shared/ui/button";
import { ICON } from "@/shared/ui/icon";
import { SimpleTooltip } from "@/shared/ui/tooltip";
import { SettingRow, SettingsSection } from "./SettingRow";

type Outcome = { ok: true; restored: boolean } | { ok: false; error: AppError };

/** The core refuses a restore while System-wide runs or is switching (`invalid_state` / `session_busy`). */
function systemWideRunning(session: Session | null): boolean {
  if (session?.mode !== "systemWide") return false;
  return session.state !== "off" && session.state !== "error";
}

function outcomeText({ t, errorText }: Translator, outcome: Outcome): string {
  // The engine clears the restore-needed state on any Ok, so `restored: false` means there was nothing to undo.
  if (outcome.ok) return outcome.restored ? t("settings.restore.done") : t("settings.restore.clean");
  if (outcome.error.code === "elevation_declined") return t("settings.restore.declined");
  if (outcome.error.code === "internal") return t("settings.restore.failed");
  return errorText(outcome.error);
}

function OutcomeLine({ outcome }: { outcome: Outcome | null }) {
  const tr = useT();
  return (
    <p aria-live="polite" className="m-0 max-w-[560px] text-sm">
      {outcome ? (
        <span className={`inline-flex gap-1.5 ${outcome.ok ? "text-ok-text" : "text-err-text"}`}>
          {outcome.ok ? (
            <CircleCheck {...ICON} className="mt-0.5 size-[13px] shrink-0" />
          ) : (
            <CircleAlert {...ICON} className="mt-0.5 size-[13px] shrink-0" />
          )}
          {outcomeText(tr, outcome)}
        </span>
      ) : null}
    </p>
  );
}

function useRestore() {
  const dismissNotice = useAppStore((s) => s.dismissNotice);
  const [running, setRunning] = useState(false);
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  const restore = async () => {
    if (running) return;
    setRunning(true);
    setOutcome(null);
    try {
      const { restored } = await invoke("network_restore");
      dismissNotice("networkRestoreNeeded");
      setOutcome({ ok: true, restored });
    } catch (err) {
      setOutcome({ ok: false, error: toAppError(err) });
    } finally {
      setRunning(false);
    }
  };
  return { restore, running, outcome };
}

/** Мережа: "Відновити мережеві налаштування", separated at the bottom; UAC is raised by the core on click. */
export function NetworkSection() {
  const { t } = useT();
  const blocked = systemWideRunning(useSession());
  const { restore, running, outcome } = useRestore();
  const button = (
    <Button
      aria-disabled={blocked || running || undefined}
      aria-busy={running || undefined}
      onClick={blocked || running ? undefined : () => void restore()}
    >
      {running ? <LoaderCircle {...ICON} className="spin" /> : <Shield {...ICON} />}
      {running ? t("banner.restore.running") : t("banner.restore.action")}
    </Button>
  );
  return (
    <SettingsSection id="settings-network" title={t("settings.nav.network")}>
      <SettingRow label={t("settings.restore")} help={t("settings.restore.help")} stacked>
        {() => (
          <>
            {blocked ? <SimpleTooltip content={t("settings.restore.busy")}>{button}</SimpleTooltip> : button}
            <OutcomeLine outcome={outcome} />
          </>
        )}
      </SettingRow>
    </SettingsSection>
  );
}
