import type { Settings } from "@contracts";
import { SortByTypeRow } from "@/features/categories/CategoriesEditor";
import { useT } from "@/shared/i18n";
import { FolderRow } from "./FolderRow";
import { MaxActiveRow } from "./MaxActiveRow";
import { SettingsSection } from "./SettingRow";

/** Завантаження (DES-2, DES-4): folder, max active, then sorting by type with its category editor (L09). */
export function DownloadsSection({ settings }: { settings: Settings }) {
  const { t } = useT();
  return (
    <SettingsSection id="settings-downloads" title={t("settings.nav.downloads")}>
      <FolderRow path={settings.downloadDir} />
      <MaxActiveRow value={settings.maxActiveDownloads} />
      <SortByTypeRow categories={settings.categories} downloadDir={settings.downloadDir} />
    </SettingsSection>
  );
}
