import type { SpeedLimit } from "@contracts";
import { SettingRow } from "@/features/settings/SettingRow";
import { useT } from "@/shared/i18n";
import { SettingSwitch } from "@/shared/ui/switch";
import { SpeedLimitField } from "./SpeedLimitField";
import { useGlobalLimit } from "./use-global-limit";

/** Settings → Загальні (L11): the same value as the status bar; MB/s field, then the switch; error under the row. */
export function SpeedLimitRow({ limit }: { limit: SpeedLimit }) {
  const { t } = useT();
  const editor = useGlobalLimit(limit);
  return (
    <SettingRow
      label={t("limit.title")}
      help={t("limit.settings.help")}
      saved={editor.saved}
      error={editor.error}
    >
      {(ids) => (
        <div className="flex items-center gap-3">
          <SpeedLimitField
            editor={editor}
            size="sm"
            ariaLabel={t("limit.field")}
            describedBy={`${ids.helpId} ${ids.errorId}`}
          />
          <SettingSwitch ids={ids} checked={editor.enabled} busy={editor.pending} onChange={editor.toggle} />
        </div>
      )}
    </SettingRow>
  );
}
