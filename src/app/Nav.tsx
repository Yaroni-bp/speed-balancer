import { ChartColumn, Download, LayoutDashboard, type LucideIcon, Network, Settings } from "lucide-react";
import { type MessageKey, useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { useRailLayout } from "@/shared/lib/use-media-query";
import { useAppStore, useBoot } from "@/shared/store";
import { ICON } from "@/shared/ui/icon";
import { SimpleTooltip } from "@/shared/ui/tooltip";
import { type Route, routeHref, useRoute } from "./router";

const ITEM =
  "relative flex h-9 items-center gap-2.5 rounded-sm px-2.5 font-medium text-text-2 no-underline transition-colors duration-150 max-[999px]:w-11 max-[999px]:justify-center max-[999px]:px-0";
const LABEL = "truncate max-[999px]:hidden";
const NAV_ICON = { ...ICON, className: "size-4 shrink-0" } as const;

interface NavLinkProps {
  route: Route;
  labelKey: MessageKey;
  icon: LucideIcon;
  count?: number;
}

function NavLink({ route, labelKey, icon: Icon, count }: NavLinkProps) {
  const { t } = useT();
  const rail = useRailLayout();
  const current = useRoute() === route;
  const label = t(labelKey);
  const link = (
    <a
      href={routeHref(route)}
      aria-current={current ? "page" : undefined}
      aria-label={rail ? label : undefined}
      className={cn(ITEM, current ? "bg-hover-strong text-text" : "hover:bg-hover hover:text-text")}
    >
      <Icon {...NAV_ICON} />
      <span className={LABEL}>{label}</span>
      {count ? <span className="tabular ml-auto text-text-3 text-xs max-[999px]:hidden">{count}</span> : null}
    </a>
  );
  return rail ? (
    <SimpleTooltip content={label} side="right">
      {link}
    </SimpleTooltip>
  ) : (
    link
  );
}

export function Nav() {
  const { t } = useT();
  const downloads = useAppStore((s) => s.downloads.length);
  const channels = useAppStore((s) => s.channels.length);
  const { version } = useBoot();
  return (
    <nav
      aria-label={t("nav.aria")}
      className="flex min-h-0 flex-col gap-0.5 overflow-y-auto border-line border-r bg-sidebar px-2.5 py-3 max-[999px]:items-center max-[999px]:px-2"
    >
      <NavLink route="overview" labelKey="nav.overview" icon={LayoutDashboard} />
      <NavLink route="downloads" labelKey="nav.downloads" icon={Download} count={downloads} />
      <NavLink route="channels" labelKey="nav.channels" icon={Network} count={channels} />
      <NavLink route="statistics" labelKey="nav.stats" icon={ChartColumn} />
      <div className="flex-1" />
      <div className="mt-2 border-line border-t pt-2">
        <NavLink route="settings" labelKey="nav.settings" icon={Settings} />
        {version ? (
          <p className="m-0 px-2.5 pt-1.5 text-text-3 text-xs max-[999px]:hidden">
            {t("app.version", { v: version })}
          </p>
        ) : null}
      </div>
    </nav>
  );
}
