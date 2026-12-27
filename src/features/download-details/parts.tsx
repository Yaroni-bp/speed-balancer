import type { ChannelId } from "@contracts";
import { Check, Copy } from "lucide-react";
import type { ReactNode } from "react";
import type { ChannelInfo } from "@/features/downloads/RowMeta";
import { useT } from "@/shared/i18n";
import { toAppError } from "@/shared/ipc";
import { cn } from "@/shared/lib/cn";
import { useFlash } from "@/shared/lib/use-flash";
import { useAppStore } from "@/shared/store";
import { ICON } from "@/shared/ui/icon";
import { SmallIconButton } from "@/shared/ui/small-icon-button";

export const DASH = "—";
export const NOTE_ICON = "mt-0.5 size-3.5 shrink-0 text-text-2";

// Labels on `overlay` use text-2: text-3 is only 4.45:1 there (DESIGN §3 drawer).
export const TABLE = "w-full table-fixed border-collapse text-[13px]";
export const TH = "py-1.5 text-left font-normal text-text-2 text-xs";
export const TH_NUM = "w-24 py-1.5 text-right font-normal text-text-2 text-xs";
export const TD = "h-[34px] border-line border-t p-0";
export const TD_NUM = "tabular h-[34px] border-line border-t p-0 text-right";

export function Section({
  title,
  extra,
  children,
}: {
  title: string;
  extra?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section className="border-line border-t pt-3.5 pb-1">
      <h3 className="m-0 mb-2 flex items-baseline gap-2 font-semibold text-[13.5px] leading-5">
        {title}
        {extra}
      </h3>
      {children}
    </section>
  );
}

export function KeyValue({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="grid min-h-8 grid-cols-[104px_minmax(0,1fr)] items-center gap-3">
      <dt className="text-[12.5px] text-text-2">{label}</dt>
      <dd className="m-0 flex min-w-0 items-center gap-1 text-[13px]">{children}</dd>
    </div>
  );
}

/** Truncated value with the full text on hover (paths, links, hashes). */
export function Truncated({ text, className }: { text: string; className?: string }) {
  return (
    <span title={text} className={cn("min-w-0 flex-1 truncate", className)}>
      {text}
    </span>
  );
}

/** Copy to the clipboard, then "Скопійовано" in place for 2 s (announced). */
export function CopyButton({ value }: { value: string }) {
  const { t } = useT();
  const reportError = useAppStore((s) => s.reportError);
  const copied = useFlash();
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(value);
      copied.flash();
    } catch (err) {
      reportError(toAppError(err));
    }
  };
  if (copied.on) {
    return (
      <span role="status" className="inline-flex shrink-0 items-center gap-1 font-[550] text-ok-text text-xs">
        <Check {...ICON} className="size-[13px]" />
        {t("drawer.copied")}
      </span>
    );
  }
  return (
    <SmallIconButton label={t("drawer.copy")} onClick={() => void copy()}>
      <Copy {...ICON} />
    </SmallIconButton>
  );
}

/** Channel name with its data-colour dot (table first column). */
export function ChannelCell({
  id,
  channels,
}: {
  id: ChannelId;
  channels: ReadonlyMap<ChannelId, ChannelInfo>;
}) {
  const name = channels.get(id)?.name ?? id;
  const colour = channels.get(id)?.colour;
  return (
    <span className="flex min-w-0 items-center gap-2 pr-2">
      <i aria-hidden className="size-2 shrink-0 rounded-full" style={{ background: colour }} />
      <span title={name} className="min-w-0 truncate">
        {name}
      </span>
    </span>
  );
}

export function Note({ icon, children }: { icon: ReactNode; children: ReactNode }) {
  return (
    <p className="m-0 mt-2.5 mb-2 flex items-start gap-1.5 text-[12.5px] text-text-2 leading-[1.45]">
      {icon}
      {children}
    </p>
  );
}
