import type { Settings } from "@contracts";
import { useT } from "@/shared/i18n";
import { SettingSwitch } from "@/shared/ui/switch";
import { SettingRow, SettingsSection } from "./SettingRow";
import { useSaveSetting } from "./use-save-setting";

/** "Роздавати після завершення" (FR-034): marks torrents to seed when they complete; files stay free. */
function SeedRow({ keepSeeding }: { keepSeeding: boolean }) {
  const { t, errorText } = useT();
  const { save, pending, saved, error } = useSaveSetting();
  return (
    <SettingRow
      label={t("settings.seed")}
      help={t("settings.seed.help")}
      saved={saved}
      error={error ? errorText(error) : null}
    >
      {(ids) => (
        <SettingSwitch
          ids={ids}
          checked={keepSeeding}
          busy={pending}
          onChange={(next) => void save({ keepSeeding: next })}
        />
      )}
    </SettingRow>
  );
}

export function TorrentsSection({ settings }: { settings: Settings }) {
  const { t } = useT();
  return (
    <SettingsSection id="settings-torrents" title={t("settings.nav.torrents")}>
      <SeedRow keepSeeding={settings.keepSeeding} />
    </SettingsSection>
  );
}
