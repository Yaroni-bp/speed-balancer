import { Folder, Info } from "lucide-react";
import { useState } from "react";
import { finishedWhen } from "@/features/downloads/model";
import { localeOf, useT } from "@/shared/i18n";
import { useBrowserStatus } from "@/shared/store";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { ICON } from "@/shared/ui/icon";
import { HowToDialog } from "./HowToDialog";
import { SettingRow, SettingsSection } from "./SettingRow";
import { useOpenExtensionFolder } from "./use-open-extension-folder";

/** Connected (ok + last contact) or not connected (neutral, never an error: not installed yet or browser closed). */
function ExtensionStatus() {
  const { t, lang } = useT();
  const browser = useBrowserStatus();
  if (!browser?.connected) {
    return (
      <Badge tone="neutral" tip={t("settings.ext.notConnected.tip")}>
        {t("settings.ext.notConnected")}
      </Badge>
    );
  }
  const when =
    browser.lastContactAt === null ? null : finishedWhen(browser.lastContactAt, lang, localeOf(lang));
  return (
    <span className="flex flex-wrap items-center gap-x-2.5 gap-y-1">
      <Badge tone="ok">{t("settings.ext.connected")}</Badge>
      {when ? (
        <span className="text-sm text-text-2 tabular">{t("settings.ext.lastSeen", { when })}</span>
      ) : null}
    </span>
  );
}

/** Extension row (DESIGN §3, L01): status + "Як встановити…" (how-to modal) + "Відкрити папку розширення". */
function ExtensionRow() {
  const { t, errorText } = useT();
  const [howTo, setHowTo] = useState(false);
  const folder = useOpenExtensionFolder();
  return (
    <SettingRow
      label={t("settings.ext")}
      help={t("settings.ext.help")}
      error={folder.error ? errorText(folder.error) : null}
      stacked
    >
      {() => (
        <>
          <div aria-live="polite">
            <ExtensionStatus />
          </div>
          <div className="flex flex-wrap gap-2">
            <Button onClick={() => setHowTo(true)}>
              <Info {...ICON} />
              {t("settings.ext.howTo")}
            </Button>
            <Button
              variant="ghost"
              disabled={folder.opening}
              aria-busy={folder.opening || undefined}
              onClick={folder.open}
            >
              <Folder {...ICON} />
              {t("settings.ext.openFolder")}
            </Button>
          </div>
          {howTo ? <HowToDialog onClose={() => setHowTo(false)} /> : null}
        </>
      )}
    </SettingRow>
  );
}

export function IntegrationsSection() {
  const { t } = useT();
  return (
    <SettingsSection id="settings-integrations" title={t("settings.nav.integrations")}>
      <ExtensionRow />
    </SettingsSection>
  );
}
