import { Info } from "lucide-react";
import { Popover } from "radix-ui";
import { useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { Button } from "@/shared/ui/button";
import { POPOVER } from "@/shared/ui/classes";
import { SimpleTooltip } from "@/shared/ui/tooltip";

/**
 * Info popover for Сумісний / Макс. швидкість (SPEC P1-4): who the app is for, pros/cons of each rule,
 * and the IPv6 note (SPEC A7). It renders only in System-wide mode.
 * Radix gives Esc / outside-click close and returns focus to the info button.
 */
export function BalancingInfo() {
  const { t } = useT();
  const label = t("session.balancing.info");
  return (
    <Popover.Root>
      <SimpleTooltip content={label}>
        <Popover.Trigger asChild>
          <Button variant="ghost" size="icon" aria-label={label} className="-my-1 size-7">
            <Info aria-hidden strokeWidth={1.6} />
          </Button>
        </Popover.Trigger>
      </SimpleTooltip>
      <Popover.Portal>
        <Popover.Content
          align="start"
          sideOffset={6}
          collisionPadding={8}
          aria-label={label}
          className={cn(
            POPOVER,
            "flex max-w-[min(360px,calc(100vw-16px))] flex-col gap-2 text-text-2 leading-normal",
          )}
        >
          <p className="m-0">{t("session.pop.aim")}</p>
          <p className="m-0">
            <b className="font-medium text-text">{t("session.balancing.compatible")}</b> —{" "}
            {t("session.pop.compatible")}
          </p>
          <p className="m-0">
            <b className="font-medium text-text">{t("session.balancing.maxSpeed")}</b> —{" "}
            {t("session.pop.maxSpeed")}
          </p>
          <p className="m-0 text-sm">{t("session.pop.change")}</p>
          <p className="m-0 text-sm">{t("session.pop.ipv6")}</p>
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}
