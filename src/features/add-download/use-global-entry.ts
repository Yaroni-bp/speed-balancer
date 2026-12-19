import { useEffect } from "react";
import { useAppStore } from "@/shared/store";
import { requestForIncoming } from "./model";
import { openAddDialog, useAddDialog } from "./store";

function isEditable(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return target.isContentEditable || target.closest("input, textarea, select") !== null;
}

/** Ctrl+V anywhere on the main window (outside text fields) opens the add dialog with the pasted text. */
export function useGlobalPaste(enabled: boolean): void {
  useEffect(() => {
    if (!enabled) return;
    const onPaste = (e: ClipboardEvent) => {
      if (isEditable(e.target) || useAddDialog.getState().current) return;
      e.preventDefault();
      openAddDialog(e.clipboardData?.getData("text/plain") ?? "");
    };
    document.addEventListener("paste", onPaste);
    return () => document.removeEventListener("paste", onPaste);
  }, [enabled]);
}

/** `app:incoming` and `Bootstrap.incoming` only pre-fill the dialog; nothing starts without a click. */
export function useIncoming(enabled: boolean): void {
  const pending = useAppStore((s) => s.incoming.length);
  const takeIncoming = useAppStore((s) => s.takeIncoming);
  useEffect(() => {
    if (!enabled || pending === 0) return;
    const { open } = useAddDialog.getState();
    for (const item of takeIncoming()) open(requestForIncoming(item));
  }, [enabled, pending, takeIncoming]);
}
