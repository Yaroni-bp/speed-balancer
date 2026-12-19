import { useRef } from "react";

/**
 * Radix calls onEscapeKeyDown before onOpenChange(false): Esc drops a popover's draft, an outside click keeps it.
 * `keepDraft()` answers for the open-change in progress and resets for the next one.
 */
export function useDraftDismiss() {
  const escaped = useRef(false);
  const onEscapeKeyDown = () => {
    escaped.current = true;
  };
  const keepDraft = (): boolean => {
    const keep = !escaped.current;
    escaped.current = false;
    return keep;
  };
  return { onEscapeKeyDown, keepDraft };
}
