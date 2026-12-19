import { File, type LucideIcon } from "lucide-react";
import type { ReactNode } from "react";
import { ICON } from "@/shared/ui/icon";

interface FileBlockProps {
  icon?: LucideIcon;
  name: string;
  meta: ReactNode;
}

/** Probed file / torrent preview: tile + name (full name in the tooltip) + meta line. */
export function FileBlock({ icon: Icon = File, name, meta }: FileBlockProps) {
  return (
    <div className="flex min-w-0 items-center gap-3 rounded-md border border-line-strong px-3 py-2.5">
      <span className="grid size-8 shrink-0 place-items-center rounded-sm bg-hover-strong text-text-2">
        <Icon {...ICON} className="size-4" />
      </span>
      <div className="min-w-0 flex-1">
        <div title={name} className="truncate font-medium">
          {name}
        </div>
        <div className="mt-0.5 flex flex-wrap items-center gap-x-1 gap-y-0.5 text-sm text-text-2">{meta}</div>
      </div>
    </div>
  );
}

export function FileSkeleton() {
  return (
    <div aria-hidden className="flex items-center gap-3 rounded-md border border-line-strong px-3 py-2.5">
      <span className="skeleton size-8 shrink-0" />
      <div className="flex min-w-0 flex-1 flex-col gap-2">
        <span className="skeleton h-3 w-[72%]" />
        <span className="skeleton h-2.5 w-[34%]" />
      </div>
    </div>
  );
}
