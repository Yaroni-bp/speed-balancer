import { Switch } from "radix-ui";

/** Ids of the label, helper and error lines the switch points at (a settings row or a popover head). */
interface SwitchIds {
  labelId: string;
  helpId: string;
  errorId: string;
}

interface SettingSwitchProps {
  ids: SwitchIds;
  checked: boolean;
  disabled?: boolean;
  /** Saving: the switch shows the value being written and can't be toggled again. */
  busy?: boolean;
  onChange: (checked: boolean) => void;
}

/** Switch (DES-2 `.switch`): 32 × 18 track, knob 12 px; on = text fill with a canvas knob. */
export function SettingSwitch({ ids, checked, disabled, busy, onChange }: SettingSwitchProps) {
  return (
    <Switch.Root
      checked={checked}
      disabled={disabled || busy}
      aria-busy={busy || undefined}
      aria-labelledby={ids.labelId}
      aria-describedby={`${ids.helpId} ${ids.errorId}`}
      onCheckedChange={onChange}
      className="relative h-[18px] w-8 shrink-0 rounded-full border border-line-strong bg-track p-0 transition-colors duration-100 ease-out disabled:cursor-not-allowed disabled:opacity-60 aria-busy:cursor-progress data-[state=checked]:border-text data-[state=checked]:bg-text"
    >
      <Switch.Thumb className="absolute top-0.5 left-0.5 block size-3 rounded-full bg-text-2 transition-transform duration-100 ease-out data-[state=checked]:translate-x-3.5 data-[state=checked]:bg-canvas" />
    </Switch.Root>
  );
}
