// Class strings shared by Radix-based surfaces and tables; each site adds its own width or layout via `cn`.

/** Column head of a data table on `surface` (Канали, Статистика totals). */
export const TABLE_HEAD = "h-8 px-3 text-left align-middle font-medium text-text-3 text-xs";

/** Popover panel (DESIGN §3): 340 px, `overlay`, strong hairline, `shadow-pop`, dropdown z-index. */
export const POPOVER =
  "z-20 w-[340px] max-w-[calc(100vw-16px)] rounded-md border border-line-strong bg-overlay p-3.5 text-[13px] shadow-pop";

/** Dropdown menu surface; the site sets its min width. */
export const MENU = "z-20 rounded-md border border-line-strong bg-overlay p-1 shadow-pop";

/** 36 px menu row with the keyboard/hover highlight. */
export const MENU_ITEM =
  "flex h-9 cursor-pointer items-center gap-2.5 rounded-sm px-2.5 outline-none data-[highlighted]:bg-hover";

/** Disabled menu row: not-allowed cursor, 45 % opacity. */
export const MENU_ITEM_DISABLED = "data-[disabled]:cursor-not-allowed data-[disabled]:opacity-45";
