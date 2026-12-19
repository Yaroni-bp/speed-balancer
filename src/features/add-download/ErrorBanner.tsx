import type { AppError } from "@contracts";
import { ArrowRight } from "lucide-react";
import { navigate } from "@/app/router";
import { useT } from "@/shared/i18n";
import { Banner } from "@/shared/ui/banner";
import { Button } from "@/shared/ui/button";
import { ICON } from "@/shared/ui/icon";

/** `no_channels`: no selected channel works — the way out is the Канали page. */
export function NoChannels({ onLeave }: { onLeave: () => void }) {
  const { t } = useT();
  const go = () => {
    onLeave();
    navigate("channels");
  };
  return (
    <Banner
      tone="err"
      title={t("err.no_channels")}
      actions={
        <Button size="sm" onClick={go}>
          {t("add.goChannels")}
          <ArrowRight {...ICON} />
        </Button>
      }
    />
  );
}

/** A failed command inside the dialog (the dialog stays open). */
export function ErrorBanner({ error, onLeave }: { error: AppError; onLeave: () => void }) {
  const { errorText } = useT();
  if (error.code === "no_channels") return <NoChannels onLeave={onLeave} />;
  return <Banner tone="err" title={errorText(error)} />;
}
