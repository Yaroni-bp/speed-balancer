import { FileDown, TriangleAlert } from "lucide-react";
import { useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import type { DropState } from "./use-drop-target";

/** T003 drop target: dashed outline around the window below the title bar, scrim, card with what happens. */
export function DropOverlay({ state }: { state: DropState }) {
  const { t } = useT();
  if (!state) return null;
  const reject = state === "reject";
  const Icon = reject ? TriangleAlert : FileDown;
  return (
    <div
      role="status"
      className={cn(
        "pointer-events-none fixed inset-x-3 top-12 bottom-3 z-40 grid place-items-center rounded-xl border-2 border-dashed bg-scrim",
        reject ? "border-warn" : "border-text-2",
      )}
    >
      <div className="flex max-w-[400px] flex-col items-center gap-1.5 rounded-lg border border-line-strong bg-overlay px-8 py-7 text-center shadow-modal">
        <span
          className={cn(
            "mb-1.5 grid size-12 place-items-center rounded-md bg-hover-strong",
            reject ? "text-warn-text" : "text-text",
          )}
        >
          <Icon aria-hidden className="size-6" strokeWidth={1.6} />
        </span>
        <b className="font-semibold text-lg">{t(reject ? "drop.reject.title" : "drop.title")}</b>
        <span className="text-text-2">{t(reject ? "drop.reject.body" : "drop.body")}</span>
      </div>
    </div>
  );
}
