import type { CategoryId } from "@contracts";
import { type DownloadTab, TAB_LABEL } from "@/features/downloads/model";
import { useT } from "@/shared/i18n";
import { Button } from "@/shared/ui/button";
import { EmptyState } from "@/shared/ui/empty-state";
import { CATEGORY_ICON, CATEGORY_LABEL } from "./category-model";

interface CategoryEmptyProps {
  category: CategoryId;
  tab: DownloadTab;
  query: string;
  /** Category (+ search) matches in all tabs together: > 0 means another tab has hits. */
  matchesAll: number;
  onShowAllCategories: () => void;
  onShowAllTabs: () => void;
  onResetSearch: () => void;
}

/** Empty result inside a category (DES-4): names the filter and offers the ways out (categories · tabs · search). */
export function CategoryEmpty({ category, tab, query, matchesAll, ...on }: CategoryEmptyProps) {
  const { t } = useT();
  const q = query.trim();
  const cat = t(CATEGORY_LABEL[category]);
  const elsewhere = tab !== "all" && matchesAll > 0;
  const action = (
    <div className="flex flex-wrap gap-2">
      <Button size="sm" onClick={on.onShowAllCategories}>
        {t("cat.clear")}
      </Button>
      {elsewhere ? (
        <Button size="sm" variant="ghost" onClick={on.onShowAllTabs}>
          {t("downloads.filterEmpty.allTabs")}
        </Button>
      ) : null}
      {q ? (
        <Button size="sm" variant="ghost" onClick={on.onResetSearch}>
          {t("downloads.filterEmpty.reset")}
        </Button>
      ) : null}
    </div>
  );
  return (
    <EmptyState icon={CATEGORY_ICON[category]} title={t("cat.empty.title", { cat })} action={action}>
      {q ? t("cat.empty.bodySearch", { cat, q }) : t("cat.empty.bodyTab", { tab: t(TAB_LABEL[tab]) })}
    </EmptyState>
  );
}
