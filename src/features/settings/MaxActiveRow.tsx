import { useT } from "@/shared/i18n";
import { NumberRow } from "./NumberRow";

// Contract `Settings.maxActiveDownloads`: 1..10.
const MIN_ACTIVE = 1;
const MAX_ACTIVE = 10;

export function MaxActiveRow({ value }: { value: number }) {
  const { t } = useT();
  return (
    <NumberRow
      label={t("settings.maxActive")}
      help={t("settings.maxActive.help")}
      rangeText={t("settings.maxActive.range", { n: value })}
      value={value}
      min={MIN_ACTIVE}
      max={MAX_ACTIVE}
      toPatch={(maxActiveDownloads) => ({ maxActiveDownloads })}
    />
  );
}
