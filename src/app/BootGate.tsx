import { CircleAlert, RotateCw } from "lucide-react";
import type { ReactNode } from "react";
import { Page } from "@/shared/components/Page";
import { useT } from "@/shared/i18n";
import { useBoot } from "@/shared/store";
import { loadBootstrap } from "@/shared/store/sync";
import { Button } from "@/shared/ui/button";
import { PageSkeleton } from "./PageSkeleton";

function BootError() {
  const { t, errorText } = useT();
  const { error } = useBoot();
  return (
    <Page>
      <div role="alert" className="flex max-w-[560px] gap-3 rounded-md bg-err-soft p-4 text-text">
        <CircleAlert aria-hidden className="mt-0.5 size-4 shrink-0 text-err-text" strokeWidth={1.6} />
        <div className="flex flex-col items-start gap-2">
          <p className="m-0">
            <b className="font-semibold">{t("shell.loadError.title")}</b> {error ? errorText(error) : null}
          </p>
          <Button size="sm" onClick={() => void loadBootstrap()}>
            <RotateCw aria-hidden strokeWidth={1.6} />
            {t("shell.retry")}
          </Button>
        </div>
      </div>
    </Page>
  );
}

/** Pages render only after `app_bootstrap`: skeleton while loading, the reason + retry on failure. */
export function BootGate({ children }: { children: ReactNode }) {
  const { status } = useBoot();
  if (status === "loading") return <PageSkeleton />;
  if (status === "error") return <BootError />;
  return children;
}
