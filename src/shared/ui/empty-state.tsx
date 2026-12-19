import type { LucideIcon } from "lucide-react";
import type { ReactNode } from "react";

interface EmptyStateProps {
  icon: LucideIcon;
  /** States the fact. */
  title: string;
  /** One sentence teaching the next step. */
  children?: ReactNode;
  /** One secondary action, if any. */
  action?: ReactNode;
}

/** DESIGN §3 empty state inside the list panel: 48 px tile · title · one teaching sentence · one action. */
export function EmptyState({ icon: Icon, title, children, action }: EmptyStateProps) {
  return (
    <div className="flex items-start gap-4 px-6 py-7">
      <span className="grid size-12 shrink-0 place-items-center rounded-md bg-raised text-text-2">
        <Icon aria-hidden className="size-6" strokeWidth={1.6} />
      </span>
      <div className="flex min-w-0 flex-col items-start gap-1">
        <h3 className="m-0 font-semibold text-base">{title}</h3>
        {children ? (
          <p className="m-0 max-w-[560px] text-text-2 [overflow-wrap:anywhere]">{children}</p>
        ) : null}
        {action ? <div className="mt-2">{action}</div> : null}
      </div>
    </div>
  );
}
