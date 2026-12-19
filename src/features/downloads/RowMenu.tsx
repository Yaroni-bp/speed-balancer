import type { DownloadSummary } from "@contracts";
import {
  Ellipsis,
  ExternalLink,
  FolderOpen,
  type LucideIcon,
  PanelRight,
  Pause,
  Play,
  RotateCw,
  Square,
  Trash2,
  Upload,
} from "lucide-react";
import { DropdownMenu } from "radix-ui";
import { useRef } from "react";
import { openDetails } from "@/features/download-details/store";
import { type MessageKey, useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { Button } from "@/shared/ui/button";
import { MENU, MENU_ITEM, MENU_ITEM_DISABLED } from "@/shared/ui/classes";
import { ICON } from "@/shared/ui/icon";
import { SimpleTooltip } from "@/shared/ui/tooltip";
import { canPause, canResume, canRetry, isFinished } from "./model";
import type { DownloadActions } from "./use-download-actions";

const ITEM = cn(MENU_ITEM, MENU_ITEM_DISABLED);
const ITEM_ICON = "size-4 shrink-0";

interface Entry {
  key: string;
  label: MessageKey;
  icon: LucideIcon;
  run: () => void;
}

/** State actions of a row, shared with the details drawer's action row. */
export function rowEntries(d: DownloadSummary, actions: DownloadActions): Entry[] {
  const list: Entry[] = [];
  // "Почати зараз" gets past a schedule hold, not a data cap, so a cap wait doesn't offer it.
  const startable = d.state === "queued" || (d.state === "waiting" && d.waitReason !== "dataCap");
  if (startable)
    list.push({ key: "startNow", label: "dl.startNow", icon: Play, run: () => actions.startNow(d.id) });
  if (canPause(d))
    list.push({ key: "pause", label: "dl.pause", icon: Pause, run: () => actions.pause(d.id) });
  if (canResume(d))
    list.push({ key: "resume", label: "dl.resume", icon: Play, run: () => actions.resume(d.id) });
  if (canRetry(d))
    list.push({ key: "retry", label: "dl.retry", icon: RotateCw, run: () => actions.retry(d.id) });
  if (d.state === "completed")
    list.push({ key: "open", label: "dl.open", icon: ExternalLink, run: () => actions.open(d.id, "file") });
  if (d.state === "completed" && d.kind === "torrent")
    list.push({
      key: "seedStart",
      label: "dl.startSeeding",
      icon: Upload,
      run: () => actions.seedStart(d.id),
    });
  if (d.state === "seeding" || d.state === "checking")
    list.push({ key: "seedStop", label: "dl.stopSeeding", icon: Square, run: () => actions.seedStop(d.id) });
  list.push({
    key: "folder",
    label: "dl.showInFolder",
    icon: FolderOpen,
    run: () => actions.open(d.id, "folder"),
  });
  return list;
}

interface RowMenuProps {
  d: DownloadSummary;
  actions: DownloadActions;
  /** `returnTo` gets focus back when the confirm closes (the menu trigger). */
  onRemove: (d: DownloadSummary, returnTo: HTMLElement | null) => void;
}

/** What opens after the menu has closed. */
type Followup = "details" | "remove" | null;

/** Row ⋯ menu (T002, DES-2): Подробиці, state actions, folder, destructive item last and separated. */
export function RowMenu({ d, actions, onRemove }: RowMenuProps) {
  const { t } = useT();
  const label = t("dl.more", { name: d.name });
  const trigger = useRef<HTMLButtonElement>(null);
  const followup = useRef<Followup>(null);
  // Drawer and confirm open once the menu has closed, so the menu's focus return can't pull focus out of them.
  const afterClose = (e: Event) => {
    const next = followup.current;
    followup.current = null;
    if (!next) return;
    e.preventDefault();
    if (next === "remove") onRemove(d, trigger.current);
    else openDetails(d.id, trigger.current?.closest("li") ?? trigger.current);
  };
  return (
    <DropdownMenu.Root>
      <SimpleTooltip content={label}>
        <DropdownMenu.Trigger asChild>
          <Button ref={trigger} variant="ghost" size="icon" aria-label={label}>
            <Ellipsis aria-hidden strokeWidth={1.6} />
          </Button>
        </DropdownMenu.Trigger>
      </SimpleTooltip>
      <DropdownMenu.Portal>
        <DropdownMenu.Content
          align="end"
          sideOffset={4}
          aria-label={label}
          onCloseAutoFocus={afterClose}
          className={cn(MENU, "min-w-[240px]")}
        >
          <MenuItems
            d={d}
            actions={actions}
            onFollowup={(next) => {
              followup.current = next;
            }}
          />
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}

function MenuItems({
  d,
  actions,
  onFollowup,
}: {
  d: DownloadSummary;
  actions: DownloadActions;
  onFollowup: (next: Followup) => void;
}) {
  const { t } = useT();
  const busy = actions.pending.has(d.id);
  return (
    <>
      <DropdownMenu.Item onSelect={() => onFollowup("details")} className={cn(ITEM, "text-text")}>
        <PanelRight {...ICON} className={cn(ITEM_ICON, "text-text-2")} />
        {t("dl.details")}
      </DropdownMenu.Item>
      {rowEntries(d, actions).map(({ key, label, icon: Icon, run }) => (
        <DropdownMenu.Item key={key} disabled={busy} onSelect={run} className={cn(ITEM, "text-text")}>
          <Icon {...ICON} className={cn(ITEM_ICON, "text-text-2")} />
          {t(label)}
        </DropdownMenu.Item>
      ))}
      <DropdownMenu.Separator className="mx-1.5 my-1 h-px bg-line" />
      <DropdownMenu.Item onSelect={() => onFollowup("remove")} className={cn(ITEM, "text-err-text")}>
        <Trash2 {...ICON} className={ITEM_ICON} />
        {t(isFinished(d.state) ? "dl.remove" : "dl.cancel")}
      </DropdownMenu.Item>
    </>
  );
}
