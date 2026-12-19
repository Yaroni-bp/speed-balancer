import { ArrowRight } from "lucide-react";
import { type ReactNode, useId } from "react";
import { cn } from "@/shared/lib/cn";

/** "Усі … →" navigation link in a panel header (DESIGN §4 links: ghost, arrow right, underline on hover). */
export function PanelLink({ href, children }: { href: string; children: ReactNode }) {
  return (
    <a
      href={href}
      className="inline-flex h-7 items-center gap-1.5 rounded-sm px-2 font-medium text-sm text-text-2 no-underline hover:bg-hover hover:text-text hover:underline"
    >
      {children}
      <ArrowRight aria-hidden className="size-4" strokeWidth={1.6} />
    </a>
  );
}

interface PanelHeaderProps {
  id: string;
  title: string;
  /** Muted text next to the title. */
  meta?: ReactNode;
  /** Right side of the header (badge, link). */
  end?: ReactNode;
}

function PanelHeader({ id, title, meta, end }: PanelHeaderProps) {
  return (
    <div className="flex items-center gap-2.5 px-4 pt-3.5 pb-2.5">
      <h2 id={id} className="m-0 font-semibold text-md">
        {title}
      </h2>
      {meta ? <span className="text-sm text-text-3">{meta}</span> : null}
      {end ? <div className="ml-auto flex items-center gap-2">{end}</div> : null}
    </div>
  );
}

interface PanelProps extends Omit<PanelHeaderProps, "id" | "title"> {
  /** Omit when the page's h1 already names the only panel (Канали): no header is drawn then. */
  title?: string;
  className?: string;
  children: ReactNode;
}

/** Panel (DESIGN §3): surface, hairline, radius 10, header h2 + meta; never nested. */
export function Panel({ title, meta, end, className, children }: PanelProps) {
  const id = useId();
  return (
    <section
      aria-labelledby={title ? id : undefined}
      className={cn("flex min-w-0 flex-col rounded-lg border border-line bg-surface", className)}
    >
      {title ? <PanelHeader id={id} title={title} meta={meta} end={end} /> : null}
      {children}
    </section>
  );
}
