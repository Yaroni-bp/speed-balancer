import type { Channel, ChannelRole } from "@contracts";
import { Check } from "lucide-react";
import { DropdownMenu } from "radix-ui";
import { useState } from "react";
import { type MessageKey, useT } from "@/shared/i18n";
import { invoke, toAppError } from "@/shared/ipc";
import { cn } from "@/shared/lib/cn";
import { useAppStore } from "@/shared/store";
import { MENU_ITEM_DISABLED } from "@/shared/ui/classes";

const ROLES: { role: ChannelRole; label: MessageKey; help: MessageKey }[] = [
  { role: "main", label: "priority.main", help: "priority.main.help" },
  { role: "backup", label: "priority.backup", help: "priority.backup.help" },
];

/** `channel_set_role` (FR-055); the row re-renders from the answer, a failure goes to the alert stack. */
export function useChannelRole(channel: Channel) {
  const [pending, setPending] = useState(false);
  const upsertChannel = useAppStore((s) => s.upsertChannel);
  const reportError = useAppStore((s) => s.reportError);
  const setRole = async (role: ChannelRole) => {
    if (pending || role === channel.role) return;
    setPending(true);
    try {
      upsertChannel(await invoke("channel_set_role", { id: channel.id, role }));
    } catch (err) {
      reportError(toAppError(err));
    } finally {
      setPending(false);
    }
  };
  return { pending, setRole };
}

interface PriorityMenuProps {
  role: ChannelRole;
  pending: boolean;
  onChange: (role: ChannelRole) => void;
}

/** "Пріоритет" group head + two radio items (DESIGN §3 Channel row menu); a choice applies and closes the menu. */
export function PriorityMenu({ role, pending, onChange }: PriorityMenuProps) {
  const { t } = useT();
  return (
    <DropdownMenu.Group>
      <DropdownMenu.Label className="px-2.5 pt-1.5 pb-1 font-medium text-sm text-text-2">
        {t("channel.menu.priority")}
      </DropdownMenu.Label>
      <DropdownMenu.RadioGroup value={role} onValueChange={(value) => onChange(value as ChannelRole)}>
        {ROLES.map((item) => (
          <DropdownMenu.RadioItem
            key={item.role}
            value={item.role}
            disabled={pending}
            className={cn(
              "flex min-h-11 cursor-pointer items-start gap-2.5 rounded-sm px-2.5 py-1.5 text-text outline-none",
              "data-[highlighted]:bg-hover",
              MENU_ITEM_DISABLED,
            )}
          >
            <span className="mt-0.5 grid size-4 shrink-0 place-items-center">
              <DropdownMenu.ItemIndicator>
                <Check aria-hidden className="size-4" strokeWidth={1.6} />
              </DropdownMenu.ItemIndicator>
            </span>
            <span className="flex flex-col leading-[1.35]">
              <span>{t(item.label)}</span>
              <span className="text-text-2 text-xs">{t(item.help)}</span>
            </span>
          </DropdownMenu.RadioItem>
        ))}
      </DropdownMenu.RadioGroup>
    </DropdownMenu.Group>
  );
}
