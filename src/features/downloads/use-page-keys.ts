import { useEffect, useRef } from "react";

// Open menus, the drawer and dialogs handle their own Esc first (DESIGN §4 Esc order); they're still in
// the DOM while this bubble-phase listener runs, even after Radix asked them to close.
const OVERLAY = '[role="dialog"], [role="alertdialog"], [role="menu"]';

// `code`, not `key`: Ctrl+F stays the same key on the Ukrainian layout ("а").
const isFindKey = (e: KeyboardEvent): boolean =>
  e.code === "KeyF" && (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey;

interface PageKeys {
  /** Ctrl+F on Завантаження. */
  onFind: () => void;
  /** Esc with nothing above the page; true when it did something (selection or search cleared). */
  onEscape: () => boolean;
}

/** Page-level shortcuts while Завантаження is mounted: Ctrl+F (instead of the WebView find bar) and Esc. */
export function usePageKeys(keys: PageKeys): void {
  const latest = useRef(keys);
  useEffect(() => {
    latest.current = keys;
  });
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (isFindKey(e)) {
        e.preventDefault();
        // Search sits behind the drawer or a dialog: focus can't leave their trap.
        if (!document.querySelector(OVERLAY)) latest.current.onFind();
        return;
      }
      if (e.key !== "Escape" || e.defaultPrevented || document.querySelector(OVERLAY)) return;
      if (latest.current.onEscape()) e.preventDefault();
    };
    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  }, []);
}
