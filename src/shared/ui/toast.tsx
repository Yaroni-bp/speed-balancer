import { CircleAlert, TriangleAlert, X } from "lucide-react";
import { type ReactNode, useCallback, useEffect } from "react";
import { useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { ICON } from "./icon";

/** DESIGN §3 Toast: closes itself after 6 s; at most 3 on screen. */
const TOAST_MS = 6000;
export const MAX_TOASTS = 3;

/** Closes a toast after TOAST_MS; `onDismiss` must be stable so live updates don't restart the timer. */
export function useToastTimer<T>(id: T, onDismiss: (id: T) => void): () => void {
  useEffect(() => {
    const timer = window.setTimeout(() => onDismiss(id), TOAST_MS);
    return () => window.clearTimeout(timer);
  }, [id, onDismiss]);
  return useCallback(() => onDismiss(id), [id, onDismiss]);
}

// err = a failed action (alerts, bulk partial result); warn = the 90 % data-cap warning (iter 3 frame, wider).
const TONE = {
  err: { icon: CircleAlert, iconClass: "text-err-text", box: "w-[360px] border-line" },
  warn: { icon: TriangleAlert, iconClass: "text-warn-text", box: "w-[380px] border-line-strong" },
} as const;

interface ToastProps {
  tone: keyof typeof TONE;
  onClose: () => void;
  /** ToastTitle, ToastLine and an optional action. */
  children: ReactNode;
}

/** DESIGN §3 Toast shell: icon + content + close, `overlay` with `shadow-pop`. */
export function Toast({ tone, onClose, children }: ToastProps) {
  const { t } = useT();
  const { icon: Icon, iconClass, box } = TONE[tone];
  return (
    <div className={cn("flex max-w-full gap-3 rounded-md border bg-overlay p-3.5 shadow-pop", box)}>
      <Icon {...ICON} className={cn("mt-0.5 size-4 shrink-0", iconClass)} />
      <div className="min-w-0 flex-1">{children}</div>
      <button
        type="button"
        aria-label={t("toast.close")}
        onClick={onClose}
        className="grid size-7 shrink-0 place-items-center rounded-sm text-text-2 hover:bg-hover hover:text-text"
      >
        <X {...ICON} className="size-4" />
      </button>
    </div>
  );
}

export function ToastTitle({ className, children }: { className?: string; children: ReactNode }) {
  return <p className={cn("m-0 font-semibold text-text", className)}>{children}</p>;
}

export function ToastLine({ children }: { children: ReactNode }) {
  return <p className="m-0 mt-0.5 text-sm text-text-2">{children}</p>;
}
