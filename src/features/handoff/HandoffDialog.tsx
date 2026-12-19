import type { HandoffOffer, SourceBrowser } from "@contracts";
import { Clock, Globe } from "lucide-react";
import { HttpDialog } from "@/features/add-download/HttpDialog";
import { type MessageKey, useT } from "@/shared/i18n";
import { useHandoffs } from "@/shared/store";
import { ICON } from "@/shared/ui/icon";
import { consumeOffer, discardOffer } from "./offers";

const BROWSER_NAME: Record<SourceBrowser, MessageKey> = {
  chrome: "howto.chrome",
  edge: "howto.edge",
  firefox: "howto.firefox",
};

/**
 * Source line under the title (DESIGN §3 Handoff confirm) + how many more offers wait. Browser and site come from
 * the core (CR-3): an unknown browser reads "browser", no referrer drops the " · site" part.
 */
function HandoffSource({ offer }: { offer: HandoffOffer }) {
  const { t } = useT();
  const waiting = useHandoffs().filter((h) => h.id !== offer.id).length;
  return (
    <div className="-mt-1 flex flex-col gap-1.5">
      <div className="flex min-w-0 items-center gap-2 text-sm text-text-2">
        <Globe {...ICON} className="size-4 shrink-0 text-text-3" />
        <span className="shrink-0 font-medium">
          {offer.sourceBrowser
            ? t("handoff.source", { browser: t(BROWSER_NAME[offer.sourceBrowser]) })
            : t("handoff.sourceBrowser")}
        </span>
        {offer.siteHost ? (
          <>
            <span aria-hidden className="shrink-0 text-text-3">
              ·
            </span>
            <span title={offer.siteHost} className="min-w-0 truncate">
              {offer.siteHost}
            </span>
          </>
        ) : null}
      </div>
      {waiting > 0 ? (
        <p className="m-0 inline-flex items-center gap-1.5 text-[12.5px] text-text-2 tabular">
          <Clock {...ICON} className="size-3.5 shrink-0" />
          {t("handoff.queue", { n: waiting })}
        </p>
      ) : null}
    </div>
  );
}

/**
 * Browser handoff confirm (L01): the New-download dialog prefilled from the offer; Start or Cancel ends the offer.
 * An offer gone from the store while open was expired by the core (`app:handoff-expired`); Start/Cancel close first.
 */
export function HandoffDialog({ offer, onClose }: { offer: HandoffOffer; onClose: () => void }) {
  const expired = !useHandoffs().some((h) => h.id === offer.id);
  const release = (consumed: boolean) => (consumed ? consumeOffer(offer.id) : discardOffer(offer.id));
  return (
    <HttpDialog
      initialUrl={offer.url}
      onClose={onClose}
      handoff={{ offer, expired, header: <HandoffSource offer={offer} />, release }}
    />
  );
}
