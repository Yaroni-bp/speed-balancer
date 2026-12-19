import type { Channel } from "@contracts";
import { Database, Ellipsis, type LucideIcon, Minus, Plus } from "lucide-react";
import { DropdownMenu, Popover } from "radix-ui";
import { useId, useRef, useState } from "react";
import { formatLimit, LimitIcon } from "@/features/speed-limit/model";
import { useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { useDraftDismiss } from "@/shared/lib/use-draft-dismiss";
import { Button } from "@/shared/ui/button";
import { MENU, MENU_ITEM, MENU_ITEM_DISABLED, POPOVER } from "@/shared/ui/classes";
import { ICON } from "@/shared/ui/icon";
import { SimpleTooltip } from "@/shared/ui/tooltip";
import { CapPanel } from "./CapPopover";
import { formatCapBytes } from "./cap-model";
import { ChannelLimitPanel, useChannelLimit } from "./LimitPopover";
import { PriorityMenu, useChannelRole } from "./PriorityMenu";
import { useCapEditor } from "./use-cap-editor";

const ITEM = cn(MENU_ITEM, "text-text", MENU_ITEM_DISABLED);
const ITEM_ICON = "size-4 shrink-0 text-text-2";
const SEPARATOR = "mx-1.5 my-1 h-px bg-line";

/** Which popover is anchored to the row's ⋯ button. */
type Panel = "limit" | "cap";

interface ChannelMenuProps {
  channel: Channel;
  /** The row's own `channel_select` state, so the checkbox and this item never toggle twice. */
  pending: boolean;
  onToggle: (channel: Channel) => void;
}

interface PanelItemProps {
  icon: LucideIcon;
  label: string;
  value: string;
  onSelect: () => void;
}

/** "Ліміт швидкості…" / "Ліміт даних…" with the value in force right-aligned; opens its popover. */
function PanelItem({ icon: Icon, label, value, onSelect }: PanelItemProps) {
  return (
    <DropdownMenu.Item aria-haspopup="dialog" onSelect={onSelect} className={ITEM}>
      <Icon {...ICON} className={ITEM_ICON} />
      <span className="truncate">{label}</span>
      <span className="tabular ml-auto whitespace-nowrap pl-4 text-sm text-text-2">{value}</span>
    </DropdownMenu.Item>
  );
}

type RoleCommand = ReturnType<typeof useChannelRole>;

interface MenuItemsProps extends ChannelMenuProps {
  role: RoleCommand;
  onPanel: (p: Panel) => void;
}

function MenuItems({ channel, pending, onToggle, role, onPanel }: MenuItemsProps) {
  const { t, lang } = useT();
  const UseIcon = channel.selected ? Minus : Plus;
  const off = t("value.off");
  // An unreadable cap is in force (counted as reached), so "Off" would be wrong.
  const capOff = channel.capInvalid ? t("health.capped") : off;
  return (
    <>
      <DropdownMenu.Item disabled={pending} onSelect={() => onToggle(channel)} className={ITEM}>
        <UseIcon {...ICON} className={ITEM_ICON} />
        {t(channel.selected ? "channel.menu.dontUse" : "channel.menu.use")}
      </DropdownMenu.Item>
      <DropdownMenu.Separator className={SEPARATOR} />
      <PanelItem
        icon={LimitIcon}
        label={t("channel.menu.limit")}
        value={channel.limitBps === null ? off : formatLimit(channel.limitBps, lang)}
        onSelect={() => onPanel("limit")}
      />
      <PanelItem
        icon={Database}
        label={t("channel.menu.cap")}
        value={channel.cap ? formatCapBytes(channel.cap.capBytes, lang) : capOff}
        onSelect={() => onPanel("cap")}
      />
      <DropdownMenu.Separator className={SEPARATOR} />
      <PriorityMenu role={channel.role} pending={role.pending} onChange={(r) => void role.setRole(r)} />
    </>
  );
}

/**
 * Popover state of one row. The editors live beside Popover.Root so closing can still apply a typed value;
 * Esc drops the draft, an outside click keeps it.
 */
function useRowPanels(channel: Channel) {
  const [panel, setPanel] = useState<Panel | null>(null);
  const limit = useChannelLimit(channel);
  const cap = useCapEditor(channel);
  const dismiss = useDraftDismiss();
  const onOpenChange = (open: boolean) => {
    const keep = dismiss.keepDraft();
    if (!open && panel === "limit") limit.close(keep);
    if (!open && panel === "cap") cap.close(keep);
    if (!open) setPanel(null);
  };
  return { panel, setPanel, limit, cap, onOpenChange, onEscape: dismiss.onEscapeKeyDown };
}

/** Row ⋯ menu (DESIGN §3): use / don't use · limit and cap popovers · Main/Backup radios. */
export function ChannelMenu(props: ChannelMenuProps) {
  const { channel } = props;
  const { t } = useT();
  const label = t("channel.menu", { channel: channel.name });
  const sub = t("channel.for", { channel: channel.name });
  const titleId = useId();
  const trigger = useRef<HTMLButtonElement>(null);
  const followup = useRef<Panel | null>(null);
  const p = useRowPanels(channel);
  // Row level, not in the menu: a radio closes the menu while the command is still running.
  const role = useChannelRole(channel);
  // The popover opens once the menu has closed, so the menu's focus return can't dismiss it (as RowMenu does).
  const afterMenuClose = (e: Event) => {
    const next = followup.current;
    followup.current = null;
    if (!next) return;
    e.preventDefault();
    p.setPanel(next);
  };
  return (
    <Popover.Root open={p.panel !== null} onOpenChange={p.onOpenChange}>
      <DropdownMenu.Root>
        <SimpleTooltip content={label}>
          <Popover.Anchor asChild>
            <DropdownMenu.Trigger asChild>
              <Button ref={trigger} variant="ghost" size="icon" aria-label={label}>
                <Ellipsis aria-hidden strokeWidth={1.6} />
              </Button>
            </DropdownMenu.Trigger>
          </Popover.Anchor>
        </SimpleTooltip>
        <DropdownMenu.Portal>
          <DropdownMenu.Content
            align="end"
            sideOffset={4}
            aria-label={label}
            onCloseAutoFocus={afterMenuClose}
            className={cn(MENU, "min-w-[300px]")}
          >
            <MenuItems
              {...props}
              role={role}
              onPanel={(next) => {
                followup.current = next;
              }}
            />
          </DropdownMenu.Content>
        </DropdownMenu.Portal>
      </DropdownMenu.Root>
      <Popover.Portal>
        <Popover.Content
          align="end"
          sideOffset={6}
          collisionPadding={12}
          avoidCollisions
          aria-labelledby={titleId}
          onEscapeKeyDown={p.onEscape}
          onCloseAutoFocus={(e) => {
            e.preventDefault();
            trigger.current?.focus();
          }}
          // Fits, flips or scrolls (DESIGN §4 Overlays): never taller than the room Radix measured.
          className={cn(POPOVER, "max-h-[var(--radix-popover-content-available-height)] overflow-y-auto")}
        >
          {p.panel === "limit" ? <ChannelLimitPanel editor={p.limit} titleId={titleId} sub={sub} /> : null}
          {p.panel === "cap" ? (
            <CapPanel
              editor={p.cap}
              cap={channel.cap}
              invalid={channel.capInvalid}
              titleId={titleId}
              sub={sub}
            />
          ) : null}
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}
