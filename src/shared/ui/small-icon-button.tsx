import type { ReactNode } from "react";
import { Button } from "./button";
import { SimpleTooltip } from "./tooltip";

/** 26 px ghost icon button with its label as tooltip and accessible name (drawer copy/open, how-to copy). */
export function SmallIconButton({
  label,
  onClick,
  disabled,
  children,
}: {
  label: string;
  onClick: () => void;
  disabled?: boolean;
  children: ReactNode;
}) {
  return (
    <SimpleTooltip content={label}>
      <Button
        variant="ghost"
        size="icon"
        aria-label={label}
        disabled={disabled}
        onClick={onClick}
        className="size-[26px] [&_svg]:size-3.5"
      >
        {children}
      </Button>
    </SimpleTooltip>
  );
}
