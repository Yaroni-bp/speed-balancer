import type { Settings, SettingsUpdateReq } from "@contracts";
import { SpeedLimitRow } from "@/features/speed-limit/SpeedLimitRow";
import { type MessageKey, useT } from "@/shared/i18n";
import { Segmented, type SegmentOption } from "@/shared/ui/segmented";
import { AutostartRow } from "./AutostartRow";
import { SettingRow, SettingsSection } from "./SettingRow";
import { useSaveSetting } from "./use-save-setting";

type ChoiceKey = "language" | "theme";

const CHOICES: { [K in ChoiceKey]: { label: MessageKey; options: Settings[K][] } } = {
  language: { label: "settings.language", options: ["uk", "en"] },
  theme: { label: "settings.theme", options: ["dark", "light"] },
};

/** Language / theme row: a segmented control that saves on change (the store re-renders the whole UI). */
function ChoiceRow<K extends ChoiceKey>({ field, value }: { field: K; value: Settings[K] }) {
  const { t, errorText } = useT();
  const { save, pending, saved, error } = useSaveSetting();
  const { label, options } = CHOICES[field];
  const segments: SegmentOption<Settings[K]>[] = options.map((option) => ({
    value: option,
    label: t(`settings.${field}.${option}` as MessageKey),
  }));
  return (
    <SettingRow
      label={t(label)}
      help={field === "language" ? t("settings.language.help") : undefined}
      saved={saved}
      error={error ? errorText(error) : null}
    >
      {() => (
        <div className="w-[248px] max-w-full">
          <Segmented
            size="sm"
            legend={<span className="sr-only">{t(label)}</span>}
            options={segments}
            value={value}
            disabled={pending}
            // A computed key widens to an index signature; `field` is a Settings key by construction.
            onChange={(next) => void save({ [field]: next } as SettingsUpdateReq)}
          />
        </div>
      )}
    </SettingRow>
  );
}

export function GeneralSection({ settings }: { settings: Settings }) {
  const { t } = useT();
  return (
    <SettingsSection id="settings-general" title={t("settings.nav.general")}>
      <ChoiceRow field="language" value={settings.language} />
      <ChoiceRow field="theme" value={settings.theme} />
      <AutostartRow />
      <SpeedLimitRow limit={settings.speedLimit} />
    </SettingsSection>
  );
}
