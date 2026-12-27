import type { SettingsUpdateReq } from "@contracts";
import type { ReactNode } from "react";
import { useT } from "@/shared/i18n";
import { SettingSwitch } from "@/shared/ui/switch";
import { SettingRow } from "./SettingRow";
import { useSaveSetting } from "./use-save-setting";

interface SwitchRowProps {
  label: string;
  help: string;
  checked: boolean;
  toPatch: (next: boolean) => SettingsUpdateReq;
  /** Full-width line under the row (see SettingRow). */
  note?: ReactNode;
}

/** On/off settings row that saves at once: "Збережено" for 2 s, the error under the control. */
export function SwitchRow({ label, help, checked, toPatch, note }: SwitchRowProps) {
  const { errorText } = useT();
  const { save, pending, saved, error } = useSaveSetting();
  return (
    <SettingRow label={label} help={help} saved={saved} error={error ? errorText(error) : null} note={note}>
      {(ids) => (
        <SettingSwitch
          ids={ids}
          checked={checked}
          busy={pending}
          onChange={(next) => void save(toPatch(next))}
        />
      )}
    </SettingRow>
  );
}
