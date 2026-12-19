import type { CategoryId } from "@contracts";
import { Check, ChevronDown, type LucideIcon, Settings, Tag, X } from "lucide-react";
import { DropdownMenu } from "radix-ui";
import { useRef } from "react";
import { type DownloadTab, TAB_LABEL } from "@/features/downloads/model";
import { useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { Button } from "@/shared/ui/button";
import { MENU, MENU_ITEM } from "@/shared/ui/classes";
import { ICON } from "@/shared/ui/icon";
import { SimpleTooltip } from "@/shared/ui/tooltip";
import {
  CATEGORY_ICON,
  CATEGORY_IDS,
  CATEGORY_LABEL,
  type CategoryCounts,
  isCategoryId,
} from "./category-model";
import { openManageCategories } from "./manage-focus";

// The highlight is the `hover` row (DESIGN §3); `!` because the global :focus-visible outline is unlayered and would
// otherwise beat the utility, drawing the ember ring around a pointer-picked row.
const ITEM = cn(MENU_ITEM, "text-text outline-none!");
const ALL = "all";

// Stable identity, so it runs once per open: the menu starts on the checked row (DES-4 interaction rules).
const focusOnMount = (el: HTMLElement | null) => {
  if (el) requestAnimationFrame(() => el.focus());
};

interface RowProps {
  value: CategoryId | typeof ALL;
  checked: boolean;
  icon: LucideIcon;
  label: string;
  count: number;
}

function Row({ value, checked, icon: Icon, label, count }: RowProps) {
  return (
    <DropdownMenu.RadioItem
      value={value}
      ref={checked ? focusOnMount : undefined}
      className={cn(ITEM, checked && "font-medium")}
    >
      <span className="grid size-4 shrink-0 place-items-center">
        <DropdownMenu.ItemIndicator>
          <Check {...ICON} className="size-4 text-text" />
        </DropdownMenu.ItemIndicator>
      </span>
      <Icon {...ICON} className="size-4 shrink-0 text-text-2" />
      <span className="min-w-0 flex-1 truncate">{label}</span>
      <span className="tabular pl-4 font-normal text-[12.5px] text-text-2">{count}</span>
    </DropdownMenu.RadioItem>
  );
}

const Separator = () => <DropdownMenu.Separator className="mx-1.5 my-1 h-px bg-line" />;

interface CategoryMenuProps {
  /** null = all categories. */
  category: CategoryId | null;
  counts: CategoryCounts;
  tab: DownloadTab;
  query: string;
  onChange: (category: CategoryId | null) => void;
}

function ScopeLine({ tab, query }: { tab: DownloadTab; query: string }) {
  const { t } = useT();
  const q = query.trim();
  const params = { tab: t(TAB_LABEL[tab]), q };
  return (
    <p className="m-0 mt-1 border-line border-t px-2.5 pt-1.5 pb-1 text-text-2 text-xs">
      {t(q ? "cat.menu.scopeSearch" : "cat.menu.scope", params)}
    </p>
  );
}

function MenuBody({ category, counts, tab, query, onChange }: CategoryMenuProps) {
  const { t } = useT();
  const select = (value: string) => onChange(isCategoryId(value) ? value : null);
  return (
    <>
      <DropdownMenu.RadioGroup value={category ?? ALL} onValueChange={select}>
        <Row value={ALL} checked={category === null} icon={Tag} label={t("cat.all")} count={counts.all} />
        <Separator />
        {CATEGORY_IDS.map((id) => (
          <Row
            key={id}
            value={id}
            checked={category === id}
            icon={CATEGORY_ICON[id]}
            label={t(CATEGORY_LABEL[id])}
            count={counts[id]}
          />
        ))}
      </DropdownMenu.RadioGroup>
      <Separator />
      <DropdownMenu.Item onSelect={openManageCategories} className={ITEM}>
        <Settings {...ICON} className="size-4 shrink-0 text-text-2" />
        {t("cat.manage")}
      </DropdownMenu.Item>
      <ScopeLine tab={tab} query={query} />
    </>
  );
}

function TriggerContent({ category }: { category: CategoryId | null }) {
  const { t } = useT();
  const Icon = category ? CATEGORY_ICON[category] : Tag;
  return (
    <>
      <Icon {...ICON} />
      <span className="max-[1199px]:sr-only">{t("cat.button")}</span>
      {category ? (
        <>
          <span aria-hidden className="font-normal text-text-3 max-[1199px]:hidden">
            ·
          </span>
          <span className="font-medium text-text">{t(CATEGORY_LABEL[category])}</span>
        </>
      ) : null}
      <ChevronDown {...ICON} className="size-3.5! text-text-2" />
    </>
  );
}

function MenuPopup(props: CategoryMenuProps) {
  const { t } = useT();
  return (
    <DropdownMenu.Portal>
      <DropdownMenu.Content
        align="start"
        sideOffset={4}
        collisionPadding={8}
        aria-label={t("cat.menu.aria")}
        className={cn(MENU, "min-w-[280px] max-w-[calc(100vw-16px)] text-[13.5px]")}
      >
        <MenuBody {...props} />
      </DropdownMenu.Content>
    </DropdownMenu.Portal>
  );
}

function ClearButton({ onClear }: { onClear: () => void }) {
  const { t } = useT();
  return (
    <SimpleTooltip content={t("cat.clear")}>
      <Button variant="ghost" size="icon" aria-label={t("cat.clear")} onClick={onClear} className="size-7">
        <X {...ICON} />
      </Button>
    </SimpleTooltip>
  );
}

/**
 * Toolbar Категорії button + menu (DES-4 decisions 9–10): neutral like Розклад, never ember. The active category is
 * the button's value with a separate × ("Показати всі категорії"); Radix gives arrows, Esc and focus return.
 */
export function CategoryMenu(props: CategoryMenuProps) {
  const { t } = useT();
  const trigger = useRef<HTMLButtonElement>(null);
  const { category, onChange } = props;
  const label = t("cat.button.aria", { value: t(category ? CATEGORY_LABEL[category] : "cat.all") });
  const clear = () => {
    onChange(null);
    trigger.current?.focus();
  };
  return (
    <span className="mb-2 inline-flex shrink-0 items-center gap-0.5">
      <DropdownMenu.Root>
        <SimpleTooltip content={label}>
          <DropdownMenu.Trigger asChild>
            <Button
              ref={trigger}
              variant="ghost"
              size="sm"
              aria-label={label}
              className={cn(
                "gap-1.5 font-medium data-[state=open]:bg-hover-strong data-[state=open]:text-text",
                category && "text-text",
              )}
            >
              <TriggerContent category={category} />
            </Button>
          </DropdownMenu.Trigger>
        </SimpleTooltip>
        <MenuPopup {...props} />
      </DropdownMenu.Root>
      {category ? <ClearButton onClear={clear} /> : null}
    </span>
  );
}
