import { cva, type VariantProps } from "class-variance-authority";
import { Slot as SlotPrimitive } from "radix-ui";
import type { ComponentProps } from "react";
import { cn } from "@/shared/lib/cn";

// DESIGN §3 buttons. Focus ring comes from the global :focus-visible rule in design/tokens.css.
const buttonVariants = cva(
  "inline-flex shrink-0 items-center justify-center gap-2 whitespace-nowrap rounded-sm border border-transparent font-semibold text-[13.5px] transition-colors duration-150 ease-out disabled:cursor-not-allowed disabled:opacity-45 aria-disabled:cursor-not-allowed aria-disabled:opacity-45 [&_svg]:size-4 [&_svg]:shrink-0",
  {
    variants: {
      variant: {
        primary: "bg-accent text-accent-ink hover:bg-accent-hover active:bg-accent-active",
        session: "border-accent-line bg-accent-soft text-accent-text hover:bg-accent hover:text-accent-ink",
        secondary: "border-line-strong bg-raised text-text hover:bg-hover-strong",
        ghost: "text-text-2 hover:bg-hover hover:text-text",
        danger: "border-line-strong text-err-text hover:bg-hover",
      },
      size: {
        sm: "h-7 px-2.5 text-sm",
        md: "h-[34px] px-3.5",
        lg: "h-[42px] w-full px-4 text-[14.5px]",
        icon: "size-[30px] text-text-2",
      },
    },
    defaultVariants: { variant: "secondary", size: "md" },
  },
);

type ButtonProps = ComponentProps<"button"> & VariantProps<typeof buttonVariants> & { asChild?: boolean };

export function Button({
  className,
  variant,
  size,
  asChild = false,
  type = "button",
  ...props
}: ButtonProps) {
  const Comp = asChild ? SlotPrimitive.Slot : "button";
  return (
    <Comp
      type={asChild ? undefined : type}
      className={cn(buttonVariants({ variant, size }), className)}
      {...props}
    />
  );
}
