import type { ReactNode } from "react";
import { cn } from "@/shared/lib/cn";

/**
 * Page body inside the shell: padding 28 × 20 (20 × 16 in the rail layout), content max 1280 px, left-aligned.
 * Feature pages (src/features/<name>/page.tsx) render their content inside it.
 */
export function Page({ className, children }: { className?: string; children: ReactNode }) {
  return (
    <div
      className={cn(
        "flex w-full max-w-[1280px] flex-col gap-4 px-7 pt-5 pb-7 max-[999px]:px-5 max-[999px]:pt-4 max-[999px]:pb-6",
        className,
      )}
    >
      {children}
    </div>
  );
}

interface PageHeaderProps {
  title: string;
  /** One-line status under the title (text-2). */
  sub?: ReactNode;
  /** Right-aligned actions; never wrap under the title. */
  actions?: ReactNode;
}

/** Grid "title actions" / "sub sub": the sub spans the full width under the actions instead of wrapping beside them. */
export function PageHeader({ title, sub, actions }: PageHeaderProps) {
  return (
    <header className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-4 [grid-template-areas:'title_actions'_'sub_sub']">
      <h1 className="m-0 font-semibold text-xl tracking-[-0.01em] [grid-area:title]">{title}</h1>
      {actions ? <div className="flex items-center gap-2 [grid-area:actions]">{actions}</div> : null}
      {sub ? <p className="mt-1 mb-0 text-[13px] text-text-2 [grid-area:sub]">{sub}</p> : null}
    </header>
  );
}
