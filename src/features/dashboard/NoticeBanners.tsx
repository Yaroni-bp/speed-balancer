import type { AppError } from "@contracts";
import { LoaderCircle, Shield } from "lucide-react";
import { useState } from "react";
import { useT } from "@/shared/i18n";
import { invoke, toAppError } from "@/shared/ipc";
import { useAppStore, useNotices, useRestoreNeeded } from "@/shared/store";
import { Banner } from "@/shared/ui/banner";
import { Button } from "@/shared/ui/button";

// `restored: false` means leftovers are still there; the banner stays with the helper failure reason.
const NOT_RESTORED: AppError = { code: "helper_failed" };

/** P1-5 persistent banner: only a user click elevates; it never closes until `network_restore` succeeds. */
function RestoreBanner() {
  const { t, errorText } = useT();
  const dismissNotice = useAppStore((s) => s.dismissNotice);
  const [running, setRunning] = useState(false);
  const [failure, setFailure] = useState<AppError | null>(null);

  const restore = async () => {
    setRunning(true);
    setFailure(null);
    try {
      const { restored } = await invoke("network_restore");
      if (restored) dismissNotice("networkRestoreNeeded");
      else setFailure(NOT_RESTORED);
    } catch (err) {
      setFailure(toAppError(err));
    } finally {
      setRunning(false);
    }
  };

  const failureText = failure?.code === "elevation_declined" ? t("banner.restore.declined") : null;
  return (
    <Banner
      tone="warn"
      title={t("banner.restore.title")}
      actions={
        <Button size="sm" onClick={() => void restore()} disabled={running} aria-busy={running || undefined}>
          {running ? (
            <LoaderCircle aria-hidden className="spin" strokeWidth={1.6} />
          ) : (
            <Shield aria-hidden strokeWidth={1.6} />
          )}
          {running ? t("banner.restore.running") : t("banner.restore.action")}
        </Button>
      }
    >
      {t("banner.restore.reason")}
      {failure ? <span className="mt-1 block text-text-2">{failureText ?? errorText(failure)}</span> : null}
    </Banner>
  );
}

function RestoredBanner() {
  const { t } = useT();
  const dismissNotice = useAppStore((s) => s.dismissNotice);
  return (
    <Banner
      tone="info"
      title={t("banner.restored.title")}
      onDismiss={() => dismissNotice("networkRestoredAfterCrash")}
    >
      {t("banner.restored.body")}
    </Banner>
  );
}

/** Page-level notices at the top of Огляд (DESIGN §4 Overlays). */
export function NoticeBanners() {
  const notices = useNotices();
  const restored = notices.some((n) => n.code === "networkRestoredAfterCrash");
  const needed = useRestoreNeeded();
  if (!restored && !needed) return null;
  return (
    <div className="flex flex-col gap-2.5">
      {restored ? <RestoredBanner /> : null}
      {needed ? <RestoreBanner /> : null}
    </div>
  );
}
