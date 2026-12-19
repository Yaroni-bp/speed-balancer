import markUrl from "@design/assets/app-icon-16.svg";
import { type LucideIcon, Minus, Square, X } from "lucide-react";
import { useT } from "@/shared/i18n";
import { windowControls } from "@/shared/ipc";
import { cn } from "@/shared/lib/cn";
import { SimpleTooltip } from "@/shared/ui/tooltip";
import { SessionPill } from "./SessionPill";

interface CaptionProps {
  label: string;
  icon: LucideIcon;
  onClick: () => Promise<void>;
  className?: string;
}

function CaptionButton({ label, icon: Icon, onClick, className }: CaptionProps) {
  return (
    <SimpleTooltip content={label} side="bottom">
      <button
        type="button"
        aria-label={label}
        onClick={() => void onClick()}
        className={cn(
          "grid h-full w-[46px] place-items-center text-text-2 transition-colors duration-150 hover:bg-hover focus-visible:outline-offset-[-2px]",
          className,
        )}
      >
        <Icon aria-hidden className="size-3.5" strokeWidth={1.2} />
      </button>
    </SimpleTooltip>
  );
}

/** Custom Tauri title bar: drag region, brand, session pill, Windows caption buttons (close hides to tray). */
export function TitleBar() {
  const { t } = useT();
  return (
    <header
      data-tauri-drag-region
      className="flex h-9 shrink-0 select-none items-center gap-3 border-line border-b bg-chrome pl-3.5"
    >
      <div data-tauri-drag-region className="flex items-center gap-2 font-semibold text-[13px] text-text">
        <img src={markUrl} alt="" className="pointer-events-none size-[18px]" />
        {t("app.name")}
      </div>
      <div data-tauri-drag-region className="h-full flex-1" />
      <SessionPill />
      <fieldset aria-label={t("win.controls")} className="m-0 flex h-full min-w-0 border-0 p-0">
        <CaptionButton label={t("win.minimize")} icon={Minus} onClick={windowControls.minimize} />
        <CaptionButton label={t("win.maximize")} icon={Square} onClick={windowControls.toggleMaximize} />
        <CaptionButton
          label={t("win.hideToTray")}
          icon={X}
          onClick={windowControls.hideToTray}
          className="hover:bg-close-hover hover:text-close-hover-text"
        />
      </fieldset>
    </header>
  );
}
