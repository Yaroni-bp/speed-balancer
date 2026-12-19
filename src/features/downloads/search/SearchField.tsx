import { Search, X } from "lucide-react";
import { useT } from "@/shared/i18n";
import { ICON } from "@/shared/ui/icon";
import { Kbd } from "@/shared/ui/kbd";
import { SimpleTooltip } from "@/shared/ui/tooltip";

interface SearchFieldProps {
  /** Ctrl+F finds the input by this id. */
  id: string;
  query: string;
  onQuery: (query: string) => void;
}

/**
 * Toolbar search (DESIGN §3 Search field): 32 h, leading icon, neutral Kbd while empty (≥ 1200 px),
 * clear (×) while filled. The native search cancel glyph is hidden so there is one clear button.
 * It is the only toolbar part that shrinks (min 132 px, final P1-1); the placeholder ends in an ellipsis.
 */
export function SearchField({ id, query, onQuery }: SearchFieldProps) {
  const { t } = useT();
  const clear = () => {
    onQuery("");
    document.getElementById(id)?.focus();
  };
  return (
    <div className="relative mb-2 w-[240px] min-w-[132px] shrink max-[1199px]:w-[200px]">
      <label htmlFor={id} className="sr-only">
        {t("search.label")}
      </label>
      <Search
        {...ICON}
        className="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-text-3"
      />
      <input
        id={id}
        type="search"
        value={query}
        autoComplete="off"
        spellCheck={false}
        placeholder={t("search.placeholder")}
        aria-keyshortcuts="Control+F"
        onChange={(e) => onQuery(e.target.value)}
        className="h-8 w-full min-w-0 truncate rounded-sm border border-line-strong bg-input pr-9 pl-8 text-[13.5px] text-text placeholder:text-text-2 [&::-webkit-search-cancel-button]:appearance-none"
      />
      <span className="absolute top-1/2 right-1 flex -translate-y-1/2 items-center">
        {query ? (
          <SimpleTooltip content={t("search.clear")}>
            <button
              type="button"
              aria-label={t("search.clear")}
              aria-keyshortcuts="Escape"
              onClick={clear}
              className="grid size-6 place-items-center rounded-sm text-text-2 hover:bg-hover hover:text-text"
            >
              <X {...ICON} className="size-4" />
            </button>
          </SimpleTooltip>
        ) : (
          <Kbd className="mr-1 max-[1199px]:hidden">{t("search.kbd")}</Kbd>
        )}
      </span>
    </div>
  );
}
