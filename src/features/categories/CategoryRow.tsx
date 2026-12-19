import type { AppError, Categories, CategoryId } from "@contracts";
import { ChevronDown, Folder, RotateCcw } from "lucide-react";
import { type KeyboardEvent, type ReactNode, useId, useState } from "react";
import { type Translator, useT } from "@/shared/i18n";
import { pickFolder } from "@/shared/ipc";
import { cn } from "@/shared/lib/cn";
import { runPicker } from "@/shared/lib/run-picker";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { ErrorNote, Help, InputBox, inputClass } from "@/shared/ui/field";
import { ICON } from "@/shared/ui/icon";
import { SavedMark } from "@/shared/ui/saved-mark";
import { SimpleTooltip } from "@/shared/ui/tooltip";
import {
  CATEGORY_ICON,
  CATEGORY_LABEL,
  defaultCategoryDir,
  type ExtError,
  extErrorText,
  isFolderReject,
  parseExtensions,
  rejectToExtError,
  sameList,
} from "./category-model";
import { useSaveCategories, withItem } from "./use-save-categories";

/** Extension list draft: applies on Enter/blur; a local or core rejection keeps the draft and saves nothing. */
function useExtField(id: CategoryId, items: Categories["items"]) {
  const stored = items[id].extensions;
  const [draft, setDraft] = useState<string | null>(null);
  const [localError, setLocalError] = useState<ExtError | null>(null);
  // The text the last save sent: a core rejection belongs to it and goes as soon as the text changes.
  const [submitted, setSubmitted] = useState<string | null>(null);
  const saving = useSaveCategories(() => setDraft(null));
  const value = draft ?? stored.join(", ");
  const commit = () => {
    if (draft === null || saving.pending) return;
    const parsed = parseExtensions(draft, id, items);
    setLocalError(parsed.ok ? null : parsed.error);
    if (!parsed.ok) return;
    if (sameList(parsed.list, stored)) return setDraft(null);
    setSubmitted(draft);
    void saving.save(withItem(id, { extensions: parsed.list }));
  };
  const entries = value.split(",").map((entry) => entry.trim());
  const rejected = saving.error && draft !== null && draft === submitted ? saving.error : null;
  const coreError = rejected ? (rejectToExtError(rejected, id, entries) ?? rejected) : null;
  return { value, setDraft, commit, saved: saving.saved, errorText: useErrorText(localError ?? coreError) };
}

function useErrorText(error: ExtError | AppError | null): string | null {
  const { t, errorText } = useT();
  if (!error) return null;
  return "kind" in error ? extErrorText(t, error) : errorText(error);
}

/** Category folder override: Windows folder picker → whole `categories` save; reset → `folder: null`. */
function useFolderField(id: CategoryId) {
  const saving = useSaveCategories();
  const [pickError, setPickError] = useState<AppError | null>(null);
  const change = (current: string) => {
    setPickError(null);
    const save = (path: string) => saving.save(withItem(id, { folder: path }));
    return runPicker(() => pickFolder(current), save, setPickError);
  };
  const reset = () => void saving.save(withItem(id, { folder: null }));
  return { change, reset, pending: saving.pending, saved: saving.saved, error: pickError ?? saving.error };
}

function folderErrorText({ t, errorText }: Translator, error: AppError | null): string | null {
  if (!error) return null;
  return isFolderReject(error) ? t("sortType.err.notLocal") : errorText(error);
}

interface FolderFieldProps {
  id: CategoryId;
  path: string;
  custom: boolean;
  folder: ReturnType<typeof useFolderField>;
}

function ResetFolder({ pending, onReset }: { pending: boolean; onReset: () => void }) {
  const { t } = useT();
  return (
    <SimpleTooltip content={t("sortType.folder.reset")}>
      <Button
        variant="ghost"
        size="icon"
        disabled={pending}
        aria-label={t("sortType.folder.reset")}
        onClick={onReset}
      >
        <RotateCcw {...ICON} />
      </Button>
    </SimpleTooltip>
  );
}

function FolderField({ id, path, custom, folder }: FolderFieldProps) {
  const tr = useT();
  const { t } = tr;
  const base = useId();
  const error = folderErrorText(tr, folder.error);
  const tag = custom ? null : (
    <Badge tone="neutral" plain className="h-5 px-1.5 text-2xs">
      {t("sortType.folder.default")}
    </Badge>
  );
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <span className="font-medium text-sm text-text-2">{t("sortType.folder")}</span>
      <div className="flex min-w-0 items-center gap-2 max-[560px]:flex-col max-[560px]:items-stretch">
        <div className="min-w-0 flex-1">
          <InputBox icon={Folder} end={tag}>
            <input
              readOnly
              value={path}
              title={path}
              aria-label={`${t("sortType.folder")} — ${t(CATEGORY_LABEL[id])}`}
              aria-describedby={error ? `${base}-e` : undefined}
              aria-invalid={error ? true : undefined}
              className={cn(inputClass(error !== null, "h-[34px]"), !custom && "pr-20 text-text-3")}
            />
          </InputBox>
        </div>
        <Button
          disabled={folder.pending}
          aria-busy={folder.pending || undefined}
          onClick={() => void folder.change(path)}
        >
          {t("add.folder.change")}
        </Button>
        {custom ? <ResetFolder pending={folder.pending} onReset={folder.reset} /> : null}
      </div>
      {error ? <ErrorNote id={`${base}-e`}>{error}</ErrorNote> : null}
    </div>
  );
}

function ExtField({ field }: { field: ReturnType<typeof useExtField> }) {
  const { t } = useT();
  const id = useId();
  const noteId = `${id}-d`;
  const onKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key !== "Enter") return;
    e.preventDefault();
    field.commit();
  };
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <label htmlFor={id} className="font-medium text-sm text-text-2">
        {t("sortType.ext")}
      </label>
      <input
        id={id}
        value={field.value}
        spellCheck={false}
        autoComplete="off"
        aria-invalid={field.errorText ? true : undefined}
        aria-describedby={noteId}
        onChange={(e) => field.setDraft(e.target.value)}
        onKeyDown={onKeyDown}
        onBlur={field.commit}
        className={cn(inputClass(field.errorText !== null, "h-[34px]"), "tabular px-3")}
      />
      {field.errorText ? (
        <ErrorNote id={noteId}>{field.errorText}</ErrorNote>
      ) : (
        <Help id={noteId}>{t("sortType.ext.help")}</Help>
      )}
    </div>
  );
}

interface CategoryRowProps {
  id: CategoryId;
  items: Categories["items"];
  downloadDir: string;
}

/** Collapsed summary: folder truncated from the left (the folder name stays visible) + the extension list. */
function Summary({ path, exts }: { path: string; exts: string | null }) {
  return (
    <span className="flex min-w-0 gap-3 text-text-2 text-xs">
      <span
        title={path}
        className="min-w-0 max-w-[55%] truncate text-left [direction:rtl] max-[999px]:max-w-full"
      >
        {`‎${path}‎`}
      </span>
      {exts ? <span className="min-w-0 flex-1 truncate text-text-3 max-[999px]:hidden">{exts}</span> : null}
    </span>
  );
}

interface RowHeadProps {
  id: CategoryId;
  /** Folder + extensions line, shown only while collapsed. */
  summary: ReactNode;
  saved: boolean;
  open: boolean;
  bodyId: string;
  onToggle: () => void;
}

function RowHead({ id, summary, saved, open, bodyId, onToggle }: RowHeadProps) {
  const { t } = useT();
  const Icon = CATEGORY_ICON[id];
  const name = t(CATEGORY_LABEL[id]);
  return (
    <div className="grid min-h-[52px] grid-cols-[28px_minmax(0,1fr)_auto] items-center gap-3 py-1.5 pr-2 pl-3">
      <span className="grid size-7 place-items-center rounded-sm bg-raised text-text-2">
        <Icon {...ICON} className="size-4" />
      </span>
      <span className="flex min-w-0 flex-col">
        <span className="flex flex-wrap items-center gap-x-2.5 font-medium text-[13.5px]">
          {name}
          <SavedMark show={saved} className="inline-flex" />
        </span>
        {open ? null : summary}
      </span>
      <Button
        variant="ghost"
        size="sm"
        aria-expanded={open}
        aria-controls={bodyId}
        aria-label={open ? t("sortType.collapse") : t("sortType.edit.aria", { cat: name })}
        onClick={onToggle}
        className="gap-1"
      >
        {t(open ? "sortType.collapse" : "sortType.edit")}
        <ChevronDown {...ICON} className={cn("size-3.5! text-text-2", open && "rotate-180")} />
      </Button>
    </div>
  );
}

/** One disclosure row of the sort-by-type editor (DES-4 decision 11); `other` has the folder only. */
export function CategoryRow({ id, items, downloadDir }: CategoryRowProps) {
  const { t } = useT();
  const bodyId = useId();
  const [expanded, setExpanded] = useState(false);
  const ext = useExtField(id, items);
  const folder = useFolderField(id);
  const custom = items[id].folder !== null;
  const path = items[id].folder ?? defaultCategoryDir(downloadDir, id);
  // A row with an error stays open, so the reason and the draft never disappear.
  const open = expanded || ext.errorText !== null || folder.error !== null;
  const exts = id === "other" ? null : items[id].extensions.join(", ");
  return (
    <li className={cn(open && "bg-hover/60")}>
      <RowHead
        id={id}
        summary={<Summary path={path} exts={exts} />}
        saved={ext.saved || folder.saved}
        open={open}
        bodyId={bodyId}
        onToggle={() => setExpanded(!open)}
      />
      {open ? (
        <div id={bodyId} className="flex flex-col gap-3.5 pt-1 pr-4 pb-4 pl-[52px] max-[999px]:pl-4">
          <FolderField id={id} path={path} custom={custom} folder={folder} />
          {id === "other" ? (
            <p className="m-0 text-sm text-text-2">{t("sortType.other.note")}</p>
          ) : (
            <ExtField field={ext} />
          )}
        </div>
      ) : null}
    </li>
  );
}
