import type { Categories } from "@contracts";
import { Info } from "lucide-react";
import { useEffect, useRef } from "react";
import { SettingRow } from "@/features/settings/SettingRow";
import { useT } from "@/shared/i18n";
import { SettingSwitch } from "@/shared/ui/switch";
import { CategoryRow } from "./CategoryRow";
import { CATEGORY_IDS } from "./category-model";
import { takeManageFocus } from "./manage-focus";
import { useSaveCategories } from "./use-save-categories";

/** The 7 disclosure rows under the switch, only while sorting is on (DES-4 decision 11). */
function CategoriesList({ categories, downloadDir }: { categories: Categories; downloadDir: string }) {
  const { t } = useT();
  return (
    <div className="flex flex-col gap-2.5 pb-1">
      <p className="m-0 flex items-start gap-2 text-sm text-text-2">
        <Info aria-hidden strokeWidth={1.6} className="mt-0.5 size-3.5 shrink-0 text-info-text" />
        <span>{t("sortType.note")}</span>
      </p>
      <ul
        aria-label={t("sortType.editor.aria")}
        className="m-0 list-none divide-y divide-line rounded-md border border-line p-0"
      >
        {CATEGORY_IDS.map((id) => (
          <CategoryRow key={id} id={id} items={categories.items} downloadDir={downloadDir} />
        ))}
      </ul>
    </div>
  );
}

/** "Керувати категоріями…" lands here: scroll the row into view and focus the switch, once. */
function useManageFocus() {
  const row = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!takeManageFocus()) return;
    row.current?.scrollIntoView({ block: "start" });
    row.current?.querySelector<HTMLElement>('[role="switch"]')?.focus();
  }, []);
  return row;
}

interface SortByTypeProps {
  categories: Categories;
  downloadDir: string;
}

/** Settings → Завантаження "Розкладати за типом" (FR-068/069): the switch saves at once, the editor follows it. */
export function SortByTypeRow({ categories, downloadDir }: SortByTypeProps) {
  const { t, errorText } = useT();
  const row = useManageFocus();
  const { save, pending, saved, error } = useSaveCategories();
  const editor = categories.sortByType ? (
    <CategoriesList categories={categories} downloadDir={downloadDir} />
  ) : null;
  return (
    <div ref={row} className="scroll-mt-4">
      <SettingRow
        label={t("sortType.label")}
        help={t("sortType.help")}
        saved={saved}
        error={error ? errorText(error) : null}
        note={editor}
      >
        {(ids) => (
          <SettingSwitch
            ids={ids}
            checked={categories.sortByType}
            busy={pending}
            onChange={(next) => void save((current) => ({ ...current, sortByType: next }))}
          />
        )}
      </SettingRow>
    </div>
  );
}
