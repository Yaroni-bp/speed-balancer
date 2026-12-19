import type { CategoryId } from "@contracts";
import { TriangleAlert } from "lucide-react";
import { useState } from "react";
import { useT } from "@/shared/i18n";
import { pickFolder } from "@/shared/ipc";
import { runPicker } from "@/shared/lib/run-picker";
import { useSettings } from "@/shared/store";
import { FolderField, type SaveDir } from "@/shared/ui/field";
import { ICON } from "@/shared/ui/icon";
import { CATEGORY_ICON, CATEGORY_LABEL } from "./category-model";

/** The folder part of `LinkProbeResult` / `TorrentMeta` (v4). */
interface Suggestion {
  category: CategoryId;
  suggestedDir: string;
  dirFallback: boolean;
}

export interface SuggestedDir extends SaveDir {
  /** The user's own pick for this download; null = still the suggestion. */
  picked: string | null;
}

/** Folder for one download: the user's pick, else `suggestedDir`, else the settings folder (before the probe answers). */
export function useSuggestedDir(suggestion: Suggestion | null): SuggestedDir {
  const settings = useSettings();
  const [picked, setPicked] = useState<string | null>(null);
  const path = picked ?? suggestion?.suggestedDir ?? settings?.downloadDir ?? "";
  // No inline place for a picker failure: it goes to the alert toasts, like the other add-dialog pickers.
  const change = () => void runPicker(() => pickFolder(path || undefined), setPicked);
  return { path, picked, change };
}

interface NoteProps {
  suggestion: Suggestion;
  torrent: boolean;
}

/** Hint while the field is the category folder; `dirFallback` → warn line naming the category (no path on the wire). */
function FolderNote({ suggestion, torrent }: NoteProps) {
  const { t } = useT();
  const sortOn = useSettings()?.categories.sortByType === true;
  const cat = t(CATEGORY_LABEL[suggestion.category]);
  if (suggestion.dirFallback) {
    return (
      <p role="status" className="m-0 flex items-start gap-1.5 text-sm text-warn-text">
        <TriangleAlert {...ICON} className="mt-0.5 size-3.5 shrink-0" />
        <span>{t("add.category.fallback", { cat })}</span>
      </p>
    );
  }
  if (!sortOn) return null;
  const Icon = CATEGORY_ICON[suggestion.category];
  return (
    <p className="m-0 flex items-center gap-1.5 text-sm text-text-2">
      <Icon {...ICON} className="size-3.5 shrink-0" />
      <span>{t(torrent ? "add.category.hintTorrent" : "add.category.hint", { cat })}</span>
    </p>
  );
}

interface SuggestedFolderFieldProps {
  folder: SuggestedDir;
  suggestion: Suggestion | null;
  disabled: boolean;
  /** Torrent wording: the category comes from the largest file. */
  torrent?: boolean;
}

/** The add dialogs' folder field (DES-4 decision 12): starts at `suggestedDir`; the note goes once the user picks. */
export function SuggestedFolderField({
  folder,
  suggestion,
  disabled,
  torrent = false,
}: SuggestedFolderFieldProps) {
  const showNote = suggestion !== null && folder.picked === null;
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <FolderField folder={folder} disabled={disabled} />
      {showNote ? <FolderNote suggestion={suggestion} torrent={torrent} /> : null}
    </div>
  );
}
