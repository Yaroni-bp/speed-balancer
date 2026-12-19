import type { DownloadLive, DownloadSummary } from "@contracts";
import { File, FolderOpen, Magnet, Trash2, X } from "lucide-react";
import { Dialog } from "radix-ui";
import { type Ref, useRef } from "react";
import { isFinished } from "@/features/downloads/model";
import { rowEntries } from "@/features/downloads/RowMenu";
import type { DownloadActions } from "@/features/downloads/use-download-actions";
import { useT } from "@/shared/i18n";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { ICON } from "@/shared/ui/icon";
import { SimpleTooltip } from "@/shared/ui/tooltip";
import { statusBadge } from "./model";

interface HeadProps {
  d: DownloadSummary;
  live: DownloadLive | undefined;
  closeRef: Ref<HTMLButtonElement>;
}

/** Tile · name (2 lines) + status badge · close (gets focus on open). */
export function DrawerHead({ d, live, closeRef }: HeadProps) {
  const tr = useT();
  const Kind = d.kind === "torrent" ? Magnet : File;
  const badge = statusBadge(d, live, tr);
  return (
    <header className="grid grid-cols-[32px_minmax(0,1fr)_auto] items-start gap-3 pt-4 pr-3 pb-3 pl-4">
      <span className="grid size-8 place-items-center rounded-sm bg-hover-strong text-text-2">
        <Kind {...ICON} className="size-4" />
      </span>
      <div className="min-w-0">
        <Dialog.Title
          title={d.name}
          className="m-0 line-clamp-2 font-semibold text-[15px] leading-[21px] [overflow-wrap:anywhere]"
        >
          {d.name}
        </Dialog.Title>
        <div className="mt-1.5">
          <Badge tone={badge.tone} icon={badge.icon}>
            {badge.text}
          </Badge>
        </div>
      </div>
      {/* No tooltip: it would open on the initial focus and swallow the first Esc (same as the modal's ×). */}
      <Dialog.Close asChild>
        <Button
          ref={closeRef}
          variant="ghost"
          size="icon"
          aria-label={tr.t("drawer.close")}
          aria-keyshortcuts="Escape"
        >
          <X {...ICON} />
        </Button>
      </Dialog.Close>
    </header>
  );
}

interface ActionsProps {
  d: DownloadSummary;
  actions: DownloadActions;
  /** Opens the cancel / remove confirm; `returnTo` = the trash button. */
  onRemove: (d: DownloadSummary, returnTo: HTMLElement | null) => void;
}

/** Same commands as the row menu: secondary state actions · ghost "Показати в папці" · icon-only danger trash. */
export function DrawerActions({ d, actions, onRemove }: ActionsProps) {
  const { t } = useT();
  const trash = useRef<HTMLButtonElement>(null);
  const busy = actions.pending.has(d.id);
  const removeLabel = t(isFinished(d.state) ? "dl.remove" : "dl.cancel");
  const stateActions = rowEntries(d, actions).filter((e) => e.key !== "folder");
  return (
    <div className="flex items-center gap-2 border-line border-b px-4 pb-3.5">
      {stateActions.map(({ key, label, icon: Icon, run }) => (
        <Button key={key} size="sm" disabled={busy} onClick={run}>
          <Icon {...ICON} />
          {t(label)}
        </Button>
      ))}
      <Button variant="ghost" size="sm" disabled={busy} onClick={() => actions.open(d.id, "folder")}>
        <FolderOpen {...ICON} />
        {t("dl.showInFolder")}
      </Button>
      <SimpleTooltip content={removeLabel}>
        <Button
          ref={trash}
          variant="ghost"
          size="icon"
          aria-label={removeLabel}
          onClick={() => onRemove(d, trash.current)}
          className="ml-auto text-err-text hover:text-err-text"
        >
          <Trash2 {...ICON} />
        </Button>
      </SimpleTooltip>
    </div>
  );
}
