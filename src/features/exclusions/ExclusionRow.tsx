import type { ExcludedApp } from "@contracts";
import { AppWindow } from "lucide-react";
import type { ReactNode } from "react";
import { ICON } from "@/shared/ui/icon";

// Only the contract's own form reaches <img src>; anything else (another scheme, a URL) gets the fallback tile.
const PNG_DATA_URL = "data:image/png;base64,";

function AppIcon({ icon }: { icon: string | null }) {
  if (icon?.startsWith(PNG_DATA_URL)) {
    return (
      <img src={icon} alt="" width={28} height={28} className="size-7 shrink-0 rounded-sm object-contain" />
    );
  }
  return (
    <span
      aria-hidden
      className="grid size-7 shrink-0 place-items-center rounded-sm border border-line-strong border-dashed bg-raised text-text-2"
    >
      <AppWindow {...ICON} className="size-4" />
    </span>
  );
}

/** Folder part truncates, the file name always stays visible; the full path is in the tooltip. */
function PathText({ path }: { path: string }) {
  const cut = Math.max(path.lastIndexOf("\\"), path.lastIndexOf("/")) + 1;
  return (
    <span title={path} className="flex min-w-0 whitespace-nowrap text-text-2 text-xs">
      <span className="min-w-0 truncate">{path.slice(0, cut)}</span>
      <span className="shrink-0">{path.slice(cut)}</span>
    </span>
  );
}

/** One app line of both dialog views: 28 px icon · name · path · the view's action on the right. */
export function ExclusionRow({ app, children }: { app: ExcludedApp; children: ReactNode }) {
  return (
    <li className="grid min-h-[52px] grid-cols-[28px_minmax(0,1fr)_auto] items-center gap-3 border-line border-b py-1.5">
      <AppIcon icon={app.icon} />
      <div className="flex min-w-0 flex-col gap-0.5">
        <span title={app.name} className="truncate font-[550] text-[13.5px]">
          {app.name}
        </span>
        <PathText path={app.path} />
      </div>
      {children}
    </li>
  );
}

/** Scrolling list frame (max 300 px) shared by the list and the add view. */
export function AppList({ label, busy, children }: { label: string; busy?: boolean; children: ReactNode }) {
  return (
    <ul
      aria-label={label}
      aria-busy={busy || undefined}
      className="m-0 max-h-[300px] list-none overflow-y-auto overscroll-contain border-line border-t p-0"
    >
      {children}
    </ul>
  );
}

const SKELETON_WIDTHS = [62, 48, 70, 54];

/** Loading rows in the shape of `ExclusionRow`. */
export function SkeletonRows() {
  return SKELETON_WIDTHS.map((w) => (
    <li key={w} aria-hidden className="flex min-h-[52px] items-center gap-3 border-line border-b py-1.5">
      <span className="skeleton size-7 shrink-0 rounded-sm" />
      <span className="flex min-w-0 flex-1 flex-col gap-2">
        <span className="skeleton h-[11px]" style={{ width: `${w}%` }} />
        <span className="skeleton h-[9px]" style={{ width: `${w + 18}%` }} />
      </span>
    </li>
  ));
}
