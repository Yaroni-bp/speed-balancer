import type { Settings } from "@contracts";
import { useT } from "@/shared/i18n";
import { SettingsSection } from "./SettingRow";
import { SwitchRow } from "./SwitchRow";

/** Торренти: "Роздавати після завершення" (FR-034) marks torrents to seed when they complete; files stay free. */
export function TorrentsSection({ settings }: { settings: Settings }) {
  const { t } = useT();
  return (
    <SettingsSection id="settings-torrents" title={t("settings.nav.torrents")}>
      <SwitchRow
        label={t("settings.seed")}
        help={t("settings.seed.help")}
        checked={settings.keepSeeding}
        toPatch={(keepSeeding) => ({ keepSeeding })}
      />
    </SettingsSection>
  );
}
