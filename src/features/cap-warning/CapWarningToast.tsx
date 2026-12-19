import { Network } from "lucide-react";
import { navigate } from "@/app/router";
import { capDate, formatCapBytes } from "@/features/channels/cap-model";
import { useT } from "@/shared/i18n";
import { Button } from "@/shared/ui/button";
import { Toast, ToastLine, ToastTitle, useToastTimer } from "@/shared/ui/toast";
import type { CapWarning } from "./use-cap-warnings";

interface CapWarningToastProps {
  warning: CapWarning;
  /** Must be stable (see useToastTimer). */
  onDismiss: (id: number) => void;
}

/** In-app 90 % data-cap warning while the window is on screen (the hidden window gets the native toast). */
export function CapWarningToast({ warning, onDismiss }: CapWarningToastProps) {
  const { t, lang } = useT();
  const close = useToastTimer(warning.id, onDismiss);
  const { cap } = warning;
  const total = formatCapBytes(cap.capBytes, lang);
  const openChannels = () => {
    navigate("channels");
    close();
  };
  return (
    <Toast tone="warn" onClose={close}>
      <ToastTitle className="break-words">
        {t("notify.cap90.title", { channel: warning.channelName })}
      </ToastTitle>
      <ToastLine>
        {t("notify.cap90.body", {
          used: formatCapBytes(cap.usedBytes, lang),
          cap: total,
          date: capDate(cap.resetsAt, lang),
        })}
      </ToastLine>
      <Button variant="secondary" size="sm" className="mt-2.5" onClick={openChannels}>
        <Network aria-hidden strokeWidth={1.6} />
        {t("notify.cap90.open")}
      </Button>
    </Toast>
  );
}
