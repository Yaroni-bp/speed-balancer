import type { AppError } from "@contracts";
import { useState } from "react";
import { toAppError } from "@/shared/ipc";
import { useFlash } from "@/shared/lib/use-flash";

/**
 * Clipboard copy with a 2 s "copied" flag. The error stays inline: a toast behind the how-to modal
 * would be hidden from screen readers (same reason as `useOpenExtensionFolder`).
 */
export function useCopyPath() {
  const copied = useFlash();
  const [error, setError] = useState<AppError | null>(null);
  const copy = async (value: string) => {
    setError(null);
    try {
      await navigator.clipboard.writeText(value);
      copied.flash();
    } catch (err) {
      setError(toAppError(err));
    }
  };
  return { copied: copied.on, error, copy: (value: string) => void copy(value) };
}
