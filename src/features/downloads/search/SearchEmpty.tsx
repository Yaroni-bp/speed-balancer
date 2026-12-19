import { SearchX } from "lucide-react";
import { useT } from "@/shared/i18n";
import { Button } from "@/shared/ui/button";
import { EmptyState } from "@/shared/ui/empty-state";
import { type DownloadTab, TAB_LABEL } from "../model";

interface SearchEmptyProps {
  query: string;
  tab: DownloadTab;
  /** Matches in all tabs together: > 0 means another tab has hits. */
  matchesAll: number;
  onReset: () => void;
  onShowAll: () => void;
}

/** "Нічого не знайдено" for a search (DESIGN §3): reset, plus "Показати всі вкладки" when another tab has hits. */
export function SearchEmpty({ query, tab, matchesAll, onReset, onShowAll }: SearchEmptyProps) {
  const { t } = useT();
  const q = query.trim();
  const elsewhere = tab !== "all" && matchesAll > 0;
  const action = (
    <div className="flex flex-wrap gap-2">
      <Button size="sm" onClick={onReset}>
        {t("downloads.filterEmpty.reset")}
      </Button>
      {elsewhere ? (
        <Button size="sm" variant="ghost" onClick={onShowAll}>
          {t("downloads.filterEmpty.allTabs")}
        </Button>
      ) : null}
    </div>
  );
  return (
    <EmptyState icon={SearchX} title={t("downloads.filterEmpty.title")} action={action}>
      {elsewhere
        ? t("downloads.filterEmpty.bodyTab", { tab: t(TAB_LABEL[tab]), q })
        : t("downloads.filterEmpty.body", { q })}
    </EmptyState>
  );
}
