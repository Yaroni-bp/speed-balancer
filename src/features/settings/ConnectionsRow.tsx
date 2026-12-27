import { useT } from "@/shared/i18n";
import { NumberRow } from "./NumberRow";

// Contract `Settings.connectionsPerChannel`: 1..16.
const MIN_CONNECTIONS = 1;
const MAX_CONNECTIONS = 16;

export function ConnectionsRow({ value }: { value: number }) {
  const { t } = useT();
  return (
    <NumberRow
      label={t("settings.connections")}
      help={t("settings.connections.help")}
      rangeText={t("settings.connections.range", { n: value })}
      value={value}
      min={MIN_CONNECTIONS}
      max={MAX_CONNECTIONS}
      toPatch={(connectionsPerChannel) => ({ connectionsPerChannel })}
    />
  );
}
