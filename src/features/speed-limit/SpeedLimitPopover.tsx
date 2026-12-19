import type { SpeedLimit } from "@contracts";
import { Popover } from "radix-ui";
import { type ComponentProps, type ReactNode, useId, useState } from "react";
import { useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { useDraftDismiss } from "@/shared/lib/use-draft-dismiss";
import { useSettings } from "@/shared/store";
import { POPOVER } from "@/shared/ui/classes";
import { ErrorNote, Field, Help } from "@/shared/ui/field";
import { SavedMark } from "@/shared/ui/saved-mark";
import { SettingSwitch } from "@/shared/ui/switch";
import { formatLimit, LimitIcon } from "./model";
import { SpeedLimitField } from "./SpeedLimitField";
import { useGlobalLimit } from "./use-global-limit";
import type { LimitEditor } from "./use-limit-editor";

interface SpeedLimitPanelProps {
  editor: LimitEditor;
  titleId: string;
  title: string;
  /** "для <канал>" under the title (channel variant, T059). */
  sub?: string;
  help: string;
  /** Hairline foot (channel variant: "Нове значення діє за 2 с…"). */
  foot?: ReactNode;
}

/** Limit popover body (DESIGN §3, one component for L11 and L03): head + switch, scope sentence, MB/s field. */
export function SpeedLimitPanel({ editor, titleId, title, sub, help, foot }: SpeedLimitPanelProps) {
  const { t } = useT();
  const base = useId();
  const ids = { labelId: titleId, helpId: `${base}-h`, errorId: `${base}-e` };
  const fieldId = `${base}-f`;
  return (
    <div className="flex flex-col gap-3" aria-busy={editor.pending || undefined}>
      <div className="flex items-start gap-2">
        <div className="flex min-w-0 flex-col">
          <b id={titleId} className="font-semibold text-[13.5px] text-text">
            {title}
          </b>
          {sub ? (
            <span title={sub} className="truncate text-sm text-text-2">
              {sub}
            </span>
          ) : null}
        </div>
        <SavedMark show={editor.saved} />
        <span className="flex-1" />
        <SettingSwitch ids={ids} checked={editor.enabled} busy={editor.pending} onChange={editor.toggle} />
      </div>
      <p id={ids.helpId} className="m-0 text-sm text-text-2">
        {help}
      </p>
      <Field label={t("limit.field")} htmlFor={fieldId}>
        <SpeedLimitField editor={editor} size="md" id={fieldId} describedBy={ids.errorId} />
        <div id={ids.errorId} aria-live="polite">
          {editor.error ? <ErrorNote>{editor.error}</ErrorNote> : <Help>{t("limit.range")}</Help>}
        </div>
      </Field>
      {foot ? <p className="m-0 border-line border-t pt-2.5 text-sm text-text-2">{foot}</p> : null}
    </div>
  );
}

/** Status-bar trigger + popover. The editor lives beside Popover.Root so closing can still apply a typed value. */
function GlobalLimitPopover({ limit }: { limit: SpeedLimit }) {
  const { t, lang } = useT();
  const titleId = useId();
  const editor = useGlobalLimit(limit);
  const [open, setOpen] = useState(false);
  // Esc cancels the draft, an outside click keeps it.
  const dismiss = useDraftDismiss();
  const value = limit.enabled ? formatLimit(limit.bytesPerSec, lang) : null;
  const onOpenChange = (next: boolean) => {
    const keep = dismiss.keepDraft();
    if (!next) editor.close(keep);
    setOpen(next);
  };
  return (
    <Popover.Root open={open} onOpenChange={onOpenChange}>
      <Popover.Trigger asChild>
        <LimitButton current={value} />
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content
          side="top"
          align="end"
          sideOffset={6}
          collisionPadding={8}
          aria-labelledby={titleId}
          onEscapeKeyDown={dismiss.onEscapeKeyDown}
          className={POPOVER}
        >
          <SpeedLimitPanel
            editor={editor}
            titleId={titleId}
            title={t("limit.title")}
            help={t("limit.help")}
          />
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}

// ComponentProps keeps `ref` (React 19 passes it as a prop) so Popover.Trigger asChild can anchor to the button.
type LimitButtonProps = { current: string | null } & ComponentProps<"button">;

/** Ghost item 22 px (DESIGN §3): off "Ліміт швидкості" in text-2, on "Ліміт 2 МБ/с" in text 550. Never ember. */
function LimitButton({ current, className, ...rest }: LimitButtonProps) {
  const { t } = useT();
  const state = current ?? t("limit.state.off");
  const label = current ? t("limit.status.on", { value: current }) : t("limit.status.off");
  return (
    <button
      type="button"
      aria-label={t("limit.status.aria", { state })}
      className={cn(
        "flex h-[22px] items-center gap-1.5 rounded-sm px-1.5 hover:bg-hover hover:text-text focus-visible:outline-offset-0 disabled:cursor-not-allowed disabled:opacity-60 data-[state=open]:bg-hover data-[state=open]:text-text",
        current ? "font-medium text-text" : "text-text-2",
        className,
      )}
      {...rest}
    >
      <LimitIcon aria-hidden className="size-3.5" strokeWidth={1.6} />
      <span className="tabular">{label}</span>
    </button>
  );
}

/** Right end of the status bar (L11); disabled until the settings have loaded. */
export function SpeedLimitStatusItem() {
  const settings = useSettings();
  if (!settings) return <LimitButton current={null} disabled />;
  return <GlobalLimitPopover limit={settings.speedLimit} />;
}
