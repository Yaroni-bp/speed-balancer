import type { AppError } from "@contracts";
import { Folder } from "lucide-react";
import { useState } from "react";
import { useT } from "@/shared/i18n";
import { pickFolder } from "@/shared/ipc";
import { cn } from "@/shared/lib/cn";
import { runPicker } from "@/shared/lib/run-picker";
import { Button } from "@/shared/ui/button";
import { InputBox, inputClass } from "@/shared/ui/field";
import { SettingRow } from "./SettingRow";
import { useSaveSetting } from "./use-save-setting";

/** "Змінити папку…" → Windows folder picker → `settings_update {downloadDir}`; cancel changes nothing. */
function useChangeFolder(current: string) {
  const { save, pending, saved, error: saveError } = useSaveSetting();
  const [picked, setPicked] = useState("");
  const [pickError, setPickError] = useState<AppError | null>(null);
  const apply = async (path: string) => {
    setPicked(path);
    await save({ downloadDir: path });
  };
  const change = () => {
    setPickError(null);
    return runPicker(() => pickFolder(current), apply, setPickError);
  };
  return { change, pending, saved, errorMessage: useFolderErrorText(pickError ?? saveError, picked) };
}

/** `no_write_permission` names the picked folder (the saved one stays unchanged); other codes use `err.<code>`. */
function useFolderErrorText(error: AppError | null, picked: string): string | null {
  const { t, errorText } = useT();
  if (!error) return null;
  if (error.code === "no_write_permission") return t("settings.folder.noWrite", { folder: picked });
  return errorText(error);
}

export function FolderRow({ path }: { path: string }) {
  const { t } = useT();
  const { change, pending, saved, errorMessage } = useChangeFolder(path);
  return (
    <SettingRow
      label={t("settings.folder")}
      help={t("settings.folder.help")}
      saved={saved}
      error={errorMessage}
      stacked
    >
      {(ids) => (
        <div className="flex w-full max-w-[640px] items-center gap-2 max-[560px]:flex-col max-[560px]:items-stretch">
          <div className="min-w-0 flex-1">
            <InputBox icon={Folder}>
              <input
                readOnly
                value={path}
                title={path}
                aria-labelledby={ids.labelId}
                aria-describedby={errorMessage ? `${ids.helpId} ${ids.errorId}` : ids.helpId}
                aria-invalid={errorMessage ? true : undefined}
                className={cn(inputClass(errorMessage !== null, "h-[34px]"), "pr-3")}
              />
            </InputBox>
          </div>
          <Button disabled={pending} aria-busy={pending || undefined} onClick={() => void change()}>
            {t("settings.folder.change")}
          </Button>
        </div>
      )}
    </SettingRow>
  );
}
