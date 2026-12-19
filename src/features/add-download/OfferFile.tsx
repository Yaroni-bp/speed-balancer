import type { HandoffOffer } from "@contracts";
import { useT } from "@/shared/i18n";
import { formatBytes } from "@/shared/lib/format";
import { Field, Help } from "@/shared/ui/field";
import { baseName } from "./model";
import { FileBlock } from "./parts";

/** The browser's name hint, else the last URL path segment, else the whole URL (display only; the probe's name wins). */
function offerName(offer: HandoffOffer): string {
  if (offer.fileName) return offer.fileName;
  try {
    return decodeURIComponent(baseName(new URL(offer.url).pathname)) || offer.url;
  } catch {
    return offer.url;
  }
}

/** A browser offer before its probe (L01): the name and size the browser reported, plus the cookie note. */
export function OfferFile({ offer }: { offer: HandoffOffer }) {
  const { t, lang } = useT();
  const size = offer.sizeBytes === null ? t("dl.sizeUnknown") : formatBytes(offer.sizeBytes, lang);
  return (
    <Field label={t("add.file.label")}>
      <FileBlock name={offerName(offer)} meta={<span className="tabular">{size}</span>} />
      <Help>{t("handoff.cookies")}</Help>
    </Field>
  );
}
