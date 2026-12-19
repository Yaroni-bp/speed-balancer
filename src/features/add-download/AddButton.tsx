import { FileDown, Plus } from "lucide-react";
import { useT } from "@/shared/i18n";
import { useRailLayout } from "@/shared/lib/use-media-query";
import { Button } from "@/shared/ui/button";
import { ICON } from "@/shared/ui/icon";
import { Kbd } from "@/shared/ui/kbd";
import { SimpleTooltip } from "@/shared/ui/tooltip";
import { openTorrentFile } from "./pickers";
import { openAddDialog } from "./store";

/** Ghost "Відкрити .torrent": icon-only < 1000 px, where the tooltip carries the label on hover and focus. */
function OpenTorrentButton() {
  const { t } = useT();
  const rail = useRailLayout();
  const label = t("action.openTorrent");
  const button = (
    <Button variant="ghost" aria-label={label} onClick={openTorrentFile}>
      <FileDown {...ICON} />
      <span className="max-[999px]:hidden">{label}</span>
    </Button>
  );
  return rail ? <SimpleTooltip content={label}>{button}</SimpleTooltip> : button;
}

/** Page-header actions (DESIGN §3, one primary per view): ghost "Відкрити .torrent" + primary "Додати завантаження". */
export function AddButton() {
  const { t } = useT();
  return (
    <>
      <OpenTorrentButton />
      <Button variant="primary" aria-keyshortcuts="Control+V" onClick={() => openAddDialog()}>
        <Plus {...ICON} />
        {t("action.addDownload")}
        <Kbd on="onAccent" className="max-[999px]:hidden">
          {t("action.addDownload.kbd")}
        </Kbd>
      </Button>
    </>
  );
}
