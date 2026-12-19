import { X } from "lucide-react";
import { Dialog } from "radix-ui";
import { type ReactNode, type RefObject, useState } from "react";
import { useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { Button } from "@/shared/ui/button";

interface ModalProps {
  open: boolean;
  onClose: () => void;
  /** Names the action ("Нове завантаження"). */
  title: string;
  /** While true, Esc, the scrim and × do nothing (a request is in flight). */
  locked?: boolean;
  /** Confirm of a destructive action: role alertdialog, the scrim never closes it. */
  alert?: boolean;
  /** Gets focus on open instead of the first focusable (the safe button of a confirm). */
  initialFocus?: RefObject<HTMLElement | null>;
  /** Gets focus back on close; defaults to whatever was focused when the modal mounted. */
  returnTo?: HTMLElement | null;
  /** Children include a `ModalDescription` (alertdialog needs one). */
  described?: boolean;
  children: ReactNode;
}

const preventWhen = (locked: boolean) => (e: Event) => {
  if (locked) e.preventDefault();
};

function useModalFocus(initialFocus?: RefObject<HTMLElement | null>, returnTo?: HTMLElement | null) {
  // No Dialog.Trigger here, so focus goes back to whatever opened the modal (the Add button, a page element).
  const [opener] = useState(() => document.activeElement as HTMLElement | null);
  const target = returnTo ?? opener;
  const focusInitial = (e: Event) => {
    if (!initialFocus?.current) return;
    e.preventDefault();
    initialFocus.current.focus();
  };
  const restoreFocus = (e: Event) => {
    if (!target?.isConnected) return;
    e.preventDefault();
    target.focus();
  };
  return { focusInitial, restoreFocus };
}

/**
 * DESIGN §3 modal: 520 px, radius 12, scrim below the title bar, focus trapped, Esc / scrim / × close.
 * Compose the content with `ModalBody` + `ModalFooter`.
 */
export function Modal({
  open,
  onClose,
  title,
  locked = false,
  alert = false,
  children,
  ...focus
}: ModalProps) {
  const { t } = useT();
  const { focusInitial, restoreFocus } = useModalFocus(focus.initialFocus, focus.returnTo);
  return (
    <Dialog.Root open={open} onOpenChange={(next) => !next && !locked && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-x-0 top-9 bottom-0 z-40 bg-scrim" />
        <Dialog.Content
          role={alert ? "alertdialog" : "dialog"}
          // Without a description Radix wants an explicit undefined; with one it links its own id.
          {...(focus.described ? {} : { "aria-describedby": undefined })}
          onOpenAutoFocus={focusInitial}
          onEscapeKeyDown={preventWhen(locked)}
          onPointerDownOutside={preventWhen(locked || alert)}
          onCloseAutoFocus={restoreFocus}
          className="fixed top-[calc(50%+18px)] left-1/2 z-40 flex max-h-[calc(100vh-60px)] w-[520px] max-w-[calc(100vw-32px)] -translate-x-1/2 -translate-y-1/2 flex-col rounded-xl border border-line-strong bg-overlay text-text shadow-modal"
        >
          <header className="flex items-center gap-3 px-5 pt-[18px] pb-0.5">
            <Dialog.Title className="m-0 font-semibold text-lg">{title}</Dialog.Title>
            <Dialog.Close asChild>
              <Button
                variant="ghost"
                size="icon"
                disabled={locked}
                aria-label={t("dialog.close")}
                className="-mt-1 -mr-2 ml-auto"
              >
                <X aria-hidden strokeWidth={1.6} />
              </Button>
            </Dialog.Close>
          </header>
          {children}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** The sentence that explains a confirm; announced with the title. */
export function ModalDescription({ children }: { children: ReactNode }) {
  return (
    <Dialog.Description className="m-0 text-[13.5px] text-text-2 leading-normal">
      {children}
    </Dialog.Description>
  );
}

/**
 * Scrollable modal content. Once scrolled, a top hairline separates it from the header; the bottom hairline is the
 * footer's own border (final P2-7). The 1 px border is always there (transparent), so nothing shifts.
 */
export function ModalBody({ className, children }: { className?: string; children: ReactNode }) {
  const [scrolled, setScrolled] = useState(false);
  return (
    <div
      onScroll={(e) => setScrolled(e.currentTarget.scrollTop > 0)}
      className={cn(
        "flex min-h-0 flex-col gap-[18px] overflow-y-auto overscroll-contain border-t px-5 pt-[13px] pb-5",
        scrolled ? "border-line" : "border-transparent",
        className,
      )}
    >
      {children}
    </div>
  );
}

/** Footer right: ghost Скасувати · one named primary action. */
export function ModalFooter({ children }: { children: ReactNode }) {
  return <footer className="flex justify-end gap-2 border-line border-t px-5 py-3.5">{children}</footer>;
}
