import { CircleAlert } from "lucide-react";
import { type ReactNode, useId } from "react";
import { cn } from "@/shared/lib/cn";
import { ICON } from "@/shared/ui/icon";
import { SavedMark } from "@/shared/ui/saved-mark";

export interface RowIds {
  labelId: string;
  helpId: string;
  errorId: string;
}

interface SettingRowProps {
  label: string;
  help?: ReactNode;
  saved?: boolean;
  /** Error under the control (already translated). */
  error?: string | null;
  /** Folder and restore rows put the control under the text (DESIGN §3 settings row). */
  stacked?: boolean;
  /** Full-width block under the label and control (e.g. the autostart "blocked in Windows" banner). */
  note?: ReactNode;
  /** Receives the ids so the control can point aria-labelledby / aria-describedby at them. */
  children: (ids: RowIds) => ReactNode;
}

/** Settings row: label 550 + helper left, control right (or stacked), "Збережено" for 2 s, error below. */
export function SettingRow({ label, help, saved, error, stacked, note, children }: SettingRowProps) {
  const base = useId();
  const ids: RowIds = { labelId: `${base}-l`, helpId: `${base}-h`, errorId: `${base}-e` };
  const row = (
    <div
      className={cn(
        "flex min-h-10 gap-x-6 gap-y-2.5 px-4 py-3",
        stacked ? "flex-col" : "items-center justify-between max-[560px]:flex-col max-[560px]:items-start",
        note ? "pb-2.5" : undefined,
      )}
    >
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-x-2.5">
          <span id={ids.labelId} className="font-medium">
            {label}
          </span>
          <SavedMark show={saved === true} />
        </div>
        {help ? (
          <p id={ids.helpId} className="mt-0.5 mb-0 text-sm text-text-2">
            {help}
          </p>
        ) : null}
      </div>
      <div className={cn("flex min-w-0 flex-col gap-1.5", stacked ? "items-start" : "items-end")}>
        {children(ids)}
        <RowError id={ids.errorId} text={error} />
      </div>
    </div>
  );
  // One wrapper either way, so a note appearing never remounts the control (focus stays on the switch).
  return (
    <div>
      {row}
      {note ? <div className="px-4 pb-3">{note}</div> : null}
    </div>
  );
}

function RowError({ id, text }: { id: string; text?: string | null }) {
  return (
    <p id={id} role="alert" className={cn("m-0 max-w-[420px] text-err-text text-sm", !text && "hidden")}>
      {text ? (
        <span className="inline-flex gap-1.5">
          <CircleAlert {...ICON} className="mt-0.5 size-[13px] shrink-0" />
          {text}
        </span>
      ) : null}
    </p>
  );
}

/** Section card (DESIGN §3 card): h2 title, rows separated by hairlines; the id is the sub-nav jump target. */
export function SettingsSection({ id, title, children }: { id: string; title: string; children: ReactNode }) {
  const headingId = `${id}-title`;
  return (
    <section
      id={id}
      aria-labelledby={headingId}
      className="scroll-mt-4 rounded-lg border border-line bg-surface"
    >
      <h2 id={headingId} className="m-0 px-4 pt-3.5 pb-2.5 font-semibold text-md">
        {title}
      </h2>
      <div className="divide-y divide-line border-line border-t">{children}</div>
    </section>
  );
}
