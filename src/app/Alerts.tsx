import type { ReactNode } from "react";
import { CapWarningToast } from "@/features/cap-warning/CapWarningToast";
import { useCapWarnings } from "@/features/cap-warning/use-cap-warnings";
import { PartialToast } from "@/features/downloads/bulk/PartialToast";
import { usePartialToast } from "@/features/downloads/bulk/partial-store";
import { useT } from "@/shared/i18n";
import { type Alert, useAlerts, useAppStore } from "@/shared/store";
import { MAX_TOASTS, Toast, ToastLine, ToastTitle, useToastTimer } from "@/shared/ui/toast";

// Alerts carry no time; the first render that sees one stamps it, so both kinds share "newest kept".
const alertSeenAt = new WeakMap<Alert, number>();
function seenAt(alert: Alert): number {
  let at = alertSeenAt.get(alert);
  if (at === undefined) {
    at = Date.now();
    alertSeenAt.set(alert, at);
  }
  return at;
}

function AlertToast({ alert }: { alert: Alert }) {
  const { t, errorText } = useT();
  const dismiss = useAppStore((s) => s.dismissAlert);
  const close = useToastTimer(alert.id, dismiss);
  return (
    <Toast tone="err" onClose={close}>
      <ToastTitle>{t("shell.actionFailed")}</ToastTitle>
      <ToastLine>{errorText(alert.error)}</ToastLine>
    </Toast>
  );
}

/** Live region for failed actions, bulk partial results and 90 % cap warnings (max 3 in total). */
export function Alerts() {
  const alerts = useAlerts();
  const { warnings, dismiss } = useCapWarnings();
  const partial = usePartialToast((s) => s.item);
  const toasts: { at: number; node: ReactNode }[] = [
    ...alerts.map((alert) => ({
      at: seenAt(alert),
      node: <AlertToast key={`a${alert.id}`} alert={alert} />,
    })),
    ...warnings.map((w) => ({
      at: w.at,
      node: <CapWarningToast key={`c${w.id}`} warning={w} onDismiss={dismiss} />,
    })),
    ...(partial ? [{ at: partial.at, node: <PartialToast key={`p${partial.id}`} item={partial} /> }] : []),
  ];
  return (
    <div
      aria-live="polite"
      className="pointer-events-none fixed right-4 bottom-11 z-50 flex flex-col items-end gap-2 max-[999px]:bottom-4 [&>*]:pointer-events-auto"
    >
      {toasts
        .sort((a, b) => a.at - b.at)
        .slice(-MAX_TOASTS)
        .map((toast) => toast.node)}
    </div>
  );
}
