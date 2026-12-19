import type { AppError, ExcludedApp } from "@contracts";
import { ArrowLeft, Clock, FolderOpen, Info, Plus, RotateCw, Shield } from "lucide-react";
import { type RefObject, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useT } from "@/shared/i18n";
import { pickExe } from "@/shared/ipc";
import { cn } from "@/shared/lib/cn";
import { runPicker } from "@/shared/lib/run-picker";
import { useAppStore } from "@/shared/store";
import { Banner } from "@/shared/ui/banner";
import { Button } from "@/shared/ui/button";
import { EmptyState } from "@/shared/ui/empty-state";
import { ErrorNote } from "@/shared/ui/field";
import { ICON } from "@/shared/ui/icon";
import { Modal, ModalBody, ModalFooter } from "@/shared/ui/modal";
import { SimpleTooltip } from "@/shared/ui/tooltip";
import { AppPicker } from "./AppPicker";
import { AppList, ExclusionRow, SkeletonRows } from "./ExclusionRow";
import { rejectText } from "./reject-reason";
import { type Exclusions, MAX_EXCLUSIONS, pathKey } from "./use-exclusions";

type View = "list" | "add";

/** FR-063: exclusions act only while a System-wide session runs; during one, changes reach new connections only. */
function ModeNote() {
  const { t } = useT();
  const running = useAppStore(
    (s) => s.session?.mode === "systemWide" && (s.session.state === "active" || s.session.state === "paused"),
  );
  const Icon = running ? Clock : Info;
  return (
    <p
      className={cn(
        "m-0 flex items-start gap-2 rounded-sm px-2.5 py-2 text-sm text-text",
        running ? "bg-hover" : "bg-info-soft",
      )}
    >
      <Icon
        {...ICON}
        className={cn("mt-0.5 size-3.5 shrink-0", running ? "text-text-2" : "text-info-text")}
      />
      <span>{t(running ? "excl.note.session" : "excl.note.inactive")}</span>
    </p>
  );
}

interface ListProps {
  apps: ExcludedApp[];
  pending: boolean;
  onRemove: (index: number) => void;
}

function ExcludedList({ apps, pending, onRemove }: ListProps) {
  const { t } = useT();
  if (apps.length === 0) {
    return (
      <EmptyState icon={Shield} title={t("excl.empty.title")}>
        {t("excl.empty.body")}
      </EmptyState>
    );
  }
  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-baseline">
        <span className="font-medium text-sm text-text-2">{t("excl.list.aria")}</span>
        <span className="ml-auto text-sm text-text-2 tabular-nums">
          {t("excl.count", { n: apps.length })}
        </span>
      </div>
      <AppList label={t("excl.list.aria")}>
        {apps.map((app, i) => (
          <ExclusionRow key={app.path} app={app}>
            <Button
              variant="ghost"
              size="sm"
              data-remove={i}
              disabled={pending}
              aria-label={t("excl.remove.aria", { name: app.name })}
              onClick={() => onRemove(i)}
            >
              {t("excl.remove")}
            </Button>
          </ExclusionRow>
        ))}
      </AppList>
    </div>
  );
}

function ListSection({
  exclusions,
  onRemove,
}: {
  exclusions: Exclusions;
  onRemove: (index: number) => void;
}) {
  const { t, errorText } = useT();
  const { list } = exclusions;
  if (list.status === "loading") {
    return (
      <AppList label={t("excl.list.aria")} busy>
        <SkeletonRows />
      </AppList>
    );
  }
  if (list.status === "error") {
    const retry = (
      <Button size="sm" onClick={() => void exclusions.reload()}>
        <RotateCw aria-hidden strokeWidth={1.6} />
        {t("session.retry")}
      </Button>
    );
    return <Banner tone="err" title={errorText(list.error)} actions={retry} />;
  }
  return <ExcludedList apps={list.apps} pending={exclusions.pending} onRemove={onRemove} />;
}

/** Inline reason of the last failed add/remove/browse, announced politely; cleared by the next action. */
function ReasonNote({ text }: { text: string | null }) {
  return <div aria-live="polite">{text ? <ErrorNote>{text}</ErrorNote> : null}</div>;
}

function AddButton({
  full,
  onClick,
  ref,
}: {
  full: boolean;
  onClick: () => void;
  ref: RefObject<HTMLButtonElement | null>;
}) {
  const { t } = useT();
  const content = (
    <>
      <Plus aria-hidden strokeWidth={1.6} />
      {t("excl.add")}
    </>
  );
  if (!full) {
    return (
      <Button ref={ref} variant="primary" onClick={onClick}>
        {content}
      </Button>
    );
  }
  // At the limit it stays focusable so the tooltip with the reason is reachable from the keyboard.
  return (
    <SimpleTooltip content={t("excl.err.limit")} side="top">
      <Button ref={ref} variant="primary" aria-disabled="true">
        {content}
      </Button>
    </SimpleTooltip>
  );
}

/** Esc on the add view goes back to the list; the window capture listener runs before the modal's own Esc close. */
function useBackOnEscape(onBack: () => void) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      onBack();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onBack]);
}

function AddView({ exclusions, onBack }: { exclusions: Exclusions; onBack: () => void }) {
  const { t } = useT();
  const backRef = useRef<HTMLButtonElement>(null);
  useEffect(() => backRef.current?.focus(), []);
  useBackOnEscape(onBack);
  const { list } = exclusions;
  const excludedKeys = useMemo(
    () => new Set(list.status === "ready" ? list.apps.map((a) => pathKey(a.path)) : []),
    [list],
  );
  return (
    <>
      <div className="flex items-start gap-2">
        <Button
          ref={backRef}
          variant="ghost"
          size="icon"
          aria-label={t("excl.add.back")}
          title={t("excl.add.back")}
          onClick={onBack}
          className="-ml-2"
        >
          <ArrowLeft aria-hidden strokeWidth={1.6} />
        </Button>
        <p className="m-0 pt-1 text-[13.5px] text-text-2 leading-normal">{t("excl.add.lead")}</p>
      </div>
      <AppPicker
        excludedKeys={excludedKeys}
        pending={exclusions.pending}
        onAdd={(p) => void exclusions.add(p)}
      />
    </>
  );
}

/** After Remove, focus moves to the next row's Remove, or to "Додати програму" when the list is empty. */
function useRemoveFocus(exclusions: Exclusions, addRef: RefObject<HTMLButtonElement | null>) {
  const bodyRef = useRef<HTMLDivElement>(null);
  const removed = useRef<{ index: number; key: string } | null>(null);
  const { list } = exclusions;
  useEffect(() => {
    const last = removed.current;
    if (!last || list.status !== "ready") return;
    removed.current = null;
    if (list.apps.some((a) => pathKey(a.path) === last.key)) return;
    const next = Math.min(last.index, list.apps.length - 1);
    const target = bodyRef.current?.querySelector<HTMLElement>(`[data-remove="${next}"]`);
    (target ?? addRef.current)?.focus();
  }, [list, addRef]);
  const remove = (index: number) => {
    if (list.status !== "ready") return;
    const { path } = list.apps[index];
    removed.current = { index, key: pathKey(path) };
    void exclusions.remove(path);
  };
  return { bodyRef, remove };
}

/** Browse… → the Windows picker filtered to `.exe`, then `exclusion_add`; a picker failure shows inline. */
function useBrowse(exclusions: Exclusions) {
  const [error, setError] = useState<AppError | null>(null);
  const browse = () => {
    setError(null);
    return runPicker(pickExe, exclusions.add, setError);
  };
  return { browse, error };
}

/** The reason to show: a picker failure, else the last add/remove failure made while this dialog is open. */
function useReasonText(exclusions: Exclusions, pickError: AppError | null): string | null {
  const tr = useT();
  // The hook outlives the dialog; a failure from an earlier opening is not shown again.
  const [staleError] = useState(exclusions.error);
  if (pickError) return tr.errorText(pickError);
  const { error } = exclusions;
  if (!error || error === staleError) return null;
  return rejectText(tr, error, exclusions.lastPath);
}

interface ExclusionsDialogProps {
  exclusions: Exclusions;
  onClose: () => void;
}

/**
 * L06 exclusions (FR-061…064, DESIGN "Exclusions dialog"): the list and the "Додати програму" view in one modal,
 * never a modal on a modal. Every add/remove is saved at once.
 */
export function ExclusionsDialog({ exclusions, onClose }: ExclusionsDialogProps) {
  const { t } = useT();
  const [view, setView] = useState<View>("list");
  const addRef = useRef<HTMLButtonElement>(null);
  const backToList = useRef(false);
  const { bodyRef, remove } = useRemoveFocus(exclusions, addRef);
  const { browse, error: pickError } = useBrowse(exclusions);
  const reason = useReasonText(exclusions, pickError);
  const { list } = exclusions;
  const full = list.status === "ready" && list.apps.length >= MAX_EXCLUSIONS;

  useEffect(() => {
    if (view !== "list" || !backToList.current) return;
    backToList.current = false;
    addRef.current?.focus();
  }, [view]);

  const goBack = useCallback(() => {
    backToList.current = true;
    setView("list");
  }, []);

  return (
    <Modal open title={t(view === "add" ? "excl.add" : "excl.title")} onClose={onClose}>
      <ModalBody>
        <div ref={bodyRef} className="flex flex-col gap-3.5">
          {view === "add" ? (
            <AddView exclusions={exclusions} onBack={goBack} />
          ) : (
            <>
              <p className="m-0 text-[13.5px] text-text-2 leading-normal">{t("excl.intro")}</p>
              <ModeNote />
              <ListSection exclusions={exclusions} onRemove={remove} />
            </>
          )}
          <ReasonNote text={reason} />
          {view === "list" ? <p className="m-0 text-sm text-text-2">{t("excl.multi")}</p> : null}
        </div>
      </ModalBody>
      <ModalFooter>
        <Button
          variant="ghost"
          disabled={exclusions.pending}
          onClick={() => void browse()}
          className="mr-auto"
        >
          <FolderOpen aria-hidden strokeWidth={1.6} />
          {t("excl.browse")}
        </Button>
        <Button variant="ghost" onClick={onClose}>
          {t("dialog.closeBtn")}
        </Button>
        {view === "list" ? <AddButton ref={addRef} full={full} onClick={() => setView("add")} /> : null}
      </ModalFooter>
    </Modal>
  );
}
