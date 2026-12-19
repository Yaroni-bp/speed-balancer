import { CircleAlert, Info, TriangleAlert, X } from "lucide-react";
import type { ReactNode, Ref } from "react";
import { useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";

type BannerTone = "warn" | "err" | "info";

const TONE: Record<BannerTone, { box: string; icon: string; Icon: typeof Info }> = {
  warn: { box: "bg-warn-soft", icon: "text-warn-text", Icon: TriangleAlert },
  err: { box: "bg-err-soft", icon: "text-err-text", Icon: CircleAlert },
  info: { box: "bg-info-soft", icon: "text-info-text", Icon: Info },
};

interface BannerProps {
  tone: BannerTone;
  /** Bold: what happened. */
  title: string;
  /** How to recover. */
  children?: ReactNode;
  actions?: ReactNode;
  onDismiss?: () => void;
  /** Smaller padding and text inside the session panel. */
  compact?: boolean;
  ref?: Ref<HTMLDivElement>;
}

/** In-panel / page banner (DESIGN §3): soft fill, icon + bold title + recovery + optional actions, no side stripe. */
export function Banner({ tone, title, children, actions, onDismiss, compact, ref }: BannerProps) {
  const { t } = useT();
  const { box, icon, Icon } = TONE[tone];
  return (
    <div
      ref={ref}
      tabIndex={ref ? -1 : undefined}
      role={tone === "err" ? "alert" : "status"}
      className={cn(
        "flex items-start gap-2.5 rounded-md text-text leading-normal",
        compact ? "px-3 py-2.5 text-sm" : "px-3.5 py-3 text-[13px]",
        box,
      )}
    >
      <Icon aria-hidden className={cn("mt-0.5 size-4 shrink-0", icon)} strokeWidth={1.6} />
      <div className="flex min-w-0 flex-1 flex-col items-start gap-2">
        <p className="m-0">
          <b className="font-semibold">{title}</b> {children}
        </p>
        {actions ? <div className="flex flex-wrap items-center gap-2">{actions}</div> : null}
      </div>
      {onDismiss ? (
        <button
          type="button"
          aria-label={t("action.dismiss")}
          onClick={onDismiss}
          className="-my-1 grid size-7 shrink-0 place-items-center rounded-sm text-text-2 hover:bg-hover hover:text-text"
        >
          <X aria-hidden className="size-4" strokeWidth={1.6} />
        </button>
      ) : null}
    </div>
  );
}
