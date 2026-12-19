import { CircleAlert, Folder, Info, type LucideIcon } from "lucide-react";
import { type ReactNode, useId } from "react";
import { useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { Button } from "./button";
import { ICON } from "./icon";

interface FieldProps {
  label: string;
  /** Id of the control the label names; omit for groups (the label gets `labelId` instead). */
  htmlFor?: string;
  labelId?: string;
  children: ReactNode;
}

/** DESIGN §3 form field: label → control → helper or error. */
export function Field({ label, htmlFor, labelId, children }: FieldProps) {
  const labelClass = "font-medium text-sm text-text-2";
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      {htmlFor ? (
        <label htmlFor={htmlFor} className={labelClass}>
          {label}
        </label>
      ) : (
        <span id={labelId} className={labelClass}>
          {label}
        </span>
      )}
      {children}
    </div>
  );
}

export function Help({ id, children }: { id?: string; children: ReactNode }) {
  return (
    <p id={id} className="m-0 text-sm text-text-2">
      {children}
    </p>
  );
}

/** Error under a control (replaces its helper), linked by `aria-describedby`. */
export function ErrorNote({ id, children }: { id?: string; children: ReactNode }) {
  return (
    <p id={id} className="m-0 flex items-start gap-1.5 text-err-text text-sm">
      <CircleAlert {...ICON} className="mt-0.5 size-3.5 shrink-0" />
      <span>{children}</span>
    </p>
  );
}

/** Neutral helper with the info icon: a state the app chose, never warn or err (DESIGN §1). */
export function InfoNote({ id, children }: { id?: string; children: ReactNode }) {
  return (
    <p id={id} className="m-0 flex items-start gap-1.5 text-sm text-text-2">
      <Info {...ICON} className="mt-0.5 size-3.5 shrink-0" />
      <span>{children}</span>
    </p>
  );
}

/** Control border: the error ring when invalid (DESIGN §3 field error), else the strong hairline. */
export const fieldBorder = (invalid: boolean): string =>
  invalid ? "border-err shadow-[0_0_0_3px_var(--sb-err-soft)]" : "border-line-strong";

/** Text input look (DESIGN §3): the focus ring is the global :focus-visible rule on the input itself. */
export function inputClass(invalid: boolean, height = "h-10"): string {
  return cn(
    "w-full min-w-0 truncate rounded-sm border bg-input pr-9 pl-9 text-[13.5px] text-text placeholder:text-text-2",
    height,
    fieldBorder(invalid),
  );
}

/** Wraps an input with a leading icon and an optional trailing adornment (spinner). */
export function InputBox({
  icon: Icon,
  end,
  children,
}: {
  icon: LucideIcon;
  end?: ReactNode;
  children: ReactNode;
}) {
  return (
    <div className="relative min-w-0">
      <Icon
        {...ICON}
        className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-text-3"
      />
      {children}
      {end ? <span className="absolute top-1/2 right-3 -translate-y-1/2 text-text-3">{end}</span> : null}
    </div>
  );
}

/** A download's save folder and the action that picks another one. */
export interface SaveDir {
  path: string;
  change: () => void;
}

/** Save folder: read-only path box (full path in the tooltip) + "Змінити папку…" (Windows folder picker). */
export function FolderField({ folder, disabled }: { folder: SaveDir; disabled: boolean }) {
  const { t } = useT();
  const id = useId();
  return (
    <Field label={t("add.folder.label")} htmlFor={id}>
      <div className="flex min-w-0 gap-2">
        <div className="min-w-0 flex-1">
          <InputBox icon={Folder}>
            <input
              id={id}
              readOnly
              value={folder.path}
              title={folder.path}
              className={inputClass(false, "h-[34px]")}
            />
          </InputBox>
        </div>
        <Button disabled={disabled} onClick={folder.change}>
          {t("add.folder.change")}
        </Button>
      </div>
    </Field>
  );
}
