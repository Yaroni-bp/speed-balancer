import type { AppError, HandoffOffer, LinkProbeResult } from "@contracts";
import { Download, Link, LoaderCircle, RotateCw, Split } from "lucide-react";
import {
  type ClipboardEvent,
  type FormEvent,
  type ReactNode,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import {
  type SuggestedDir,
  SuggestedFolderField,
  useSuggestedDir,
} from "@/features/categories/SuggestedFolder";
import { useT } from "@/shared/i18n";
import { formatBytes } from "@/shared/lib/format";
import { useSettings } from "@/shared/store";
import { Button } from "@/shared/ui/button";
import { ErrorNote, Field, Help, InputBox, inputClass } from "@/shared/ui/field";
import { ICON } from "@/shared/ui/icon";
import { Modal, ModalBody, ModalFooter } from "@/shared/ui/modal";
import { ChannelChips, type ChannelChoice, useChannelChoice } from "./ChannelChips";
import { ErrorBanner } from "./ErrorBanner";
import { MirrorsField } from "./MirrorsField";
import { type MirrorsState, useMirrorsField } from "./mirrors";
import { isMagnet, isRetryable, requestForText } from "./model";
import { OfferFile } from "./OfferFile";
import { FileBlock, FileSkeleton } from "./parts";
import { useAddDialog } from "./store";
import { type Probe, useAddSubmit, useLinkProbe } from "./use-add-commands";

/** Field value after a text paste (replaces the selection, like the native paste); null = nothing to paste. */
function pastedValue(e: ClipboardEvent<HTMLInputElement>): string | null {
  const text = e.clipboardData.getData("text/plain");
  if (!text) return null;
  e.preventDefault();
  const el = e.currentTarget;
  const end = el.value.length;
  return el.value.slice(0, el.selectionStart ?? end) + text + el.value.slice(el.selectionEnd ?? end);
}

function LinkNote({ probe, noteId, onRetry }: { probe: Probe; noteId: string; onRetry: () => void }) {
  const { t, errorText } = useT();
  if (probe.status === "error" && probe.error.code !== "no_channels") {
    return (
      <>
        <ErrorNote id={noteId}>{errorText(probe.error)}</ErrorNote>
        {isRetryable(probe.error) ? (
          <div className="mt-0.5">
            <Button size="sm" onClick={onRetry}>
              <RotateCw {...ICON} />
              {t("add.retry")}
            </Button>
          </div>
        ) : null}
      </>
    );
  }
  if (probe.status === "probing") return <Help id={noteId}>{t("add.checking.hint")}</Help>;
  if (probe.status === "idle") return <Help id={noteId}>{t("add.link.helper")}</Help>;
  return null;
}

interface LinkFieldProps {
  url: string;
  probe: Probe;
  onChange: (value: string) => void;
  onCheck: (value: string) => void;
}

function LinkField({ url, probe, onChange, onCheck }: LinkFieldProps) {
  const { t } = useT();
  const id = useId();
  const noteId = `${id}-note`;
  const invalid = probe.status === "error" && probe.error.code !== "no_channels";
  const onPaste = (e: ClipboardEvent<HTMLInputElement>) => {
    const next = pastedValue(e);
    if (next === null) return;
    onChange(next);
    onCheck(next);
  };
  const spinner = probe.status === "probing" ? <LoaderCircle {...ICON} className="spin size-4" /> : null;
  return (
    <Field label={t("add.link.label")} htmlFor={id}>
      <InputBox icon={Link} end={spinner}>
        <input
          id={id}
          type="text"
          inputMode="url"
          spellCheck={false}
          name="url"
          autoComplete="off"
          // biome-ignore lint/a11y/noAutofocus: the dialog exists to take this one link (Add → paste → Start).
          autoFocus
          value={url}
          placeholder={t("add.link.placeholder")}
          aria-invalid={invalid || undefined}
          aria-describedby={noteId}
          onChange={(e) => onChange(e.target.value)}
          onPaste={onPaste}
          className={inputClass(invalid)}
        />
      </InputBox>
      <div aria-live="polite" className="flex flex-col gap-1.5">
        <LinkNote probe={probe} noteId={noteId} onRetry={() => onCheck(url)} />
      </div>
    </Field>
  );
}

function ProbedFile({ result, linked }: { result: LinkProbeResult; linked: boolean }) {
  const { t, lang } = useT();
  const size = result.sizeBytes === null ? t("dl.sizeUnknown") : formatBytes(result.sizeBytes, lang);
  let note = t("add.split.ok");
  if (result.sizeBytes === null) note = t("dl.single.unknownSize");
  else if (!result.rangeSupported) note = t("dl.single.noRanges");
  const meta = (
    <>
      <span className="tabular">{size}</span>
      <span aria-hidden className="text-text-3">
        ·
      </span>
      <span className="inline-flex items-center gap-1">
        <Split {...ICON} className="size-3.5 text-text-3" />
        {note}
      </span>
    </>
  );
  return (
    <Field label={t("add.file.label")}>
      <FileBlock name={result.fileName} meta={meta} />
      <Help>{t(linked ? "handoff.cookies" : "add.name.helper")}</Help>
    </Field>
  );
}

interface FooterProps {
  probing: boolean;
  /** The primary starts the download (a probed link, or a browser offer that probes on Start) instead of checking. */
  starts: boolean;
  canSubmit: boolean;
  busy: boolean;
  onCancel: () => void;
}

/** One primary that always works (critique iter-1 P0): "Перевірити посилання" → "Почати завантаження". */
function PrimaryAction({ probing, starts, canSubmit, busy }: Omit<FooterProps, "onCancel">) {
  const { t } = useT();
  if (probing) {
    return (
      <Button variant="primary" disabled aria-busy>
        <LoaderCircle {...ICON} className="spin" />
        {t("state.probing")}
      </Button>
    );
  }
  return (
    <Button type="submit" variant="primary" disabled={!canSubmit || busy} aria-busy={busy || undefined}>
      {starts ? <Download {...ICON} /> : <Link {...ICON} />}
      {t(starts ? "add.start" : "add.check")}
    </Button>
  );
}

function HttpFooter({ onCancel, ...action }: FooterProps) {
  const { t } = useT();
  return (
    <ModalFooter>
      <Button variant="ghost" disabled={action.busy} onClick={onCancel}>
        {t("dialog.cancel")}
      </Button>
      <PrimaryAction {...action} />
    </ModalFooter>
  );
}

interface ProbeBodyProps {
  probe: Probe;
  /** The browser offer while the link is still its URL (shown until the probe answers). */
  offer: HandoffOffer | null;
  choice: ChannelChoice;
  folder: SuggestedDir;
  mirrors: MirrorsState;
  busy: boolean;
  onClose: () => void;
}

function ProbeBody({ probe, offer, choice, folder, mirrors, busy, onClose }: ProbeBodyProps) {
  if (probe.status === "error" && probe.error.code === "no_channels")
    return <ErrorBanner error={probe.error} onLeave={onClose} />;
  const result = probe.status === "ok" ? probe.result : null;
  let file = offer ? <OfferFile offer={offer} /> : null;
  if (result) file = <ProbedFile result={result} linked={offer !== null} />;
  else if (!offer && probe.status === "probing") return <FileSkeleton />;
  if (!file) return null;
  return (
    <>
      {file}
      <SuggestedFolderField folder={folder} suggestion={result} disabled={busy} />
      <ChannelChips choice={choice} disabled={busy} onLeave={onClose} />
      {mirrors.enabled ? <MirrorsField mirrors={mirrors} disabled={busy} /> : null}
    </>
  );
}

const EXPIRED: AppError = { code: "not_found" };

const AUTO_CHECK_MS = 600;
// Auto-check only once a typed link looks complete; magnets switch dialogs on paste, Enter or the button only.
const LOOKS_COMPLETE = /^https?:\/\/[^\s/]+\.[^\s/]{2,}/i;

/** Runs `check` once typing pauses; `cancel` drops a pending run (paste, Enter, unmount). */
function useAutoCheck(check: (value: string) => void) {
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const cancel = () => clearTimeout(timer.current);
  useEffect(() => () => clearTimeout(timer.current), []);
  const schedule = (value: string) => {
    cancel();
    if (LOOKS_COMPLETE.test(value.trim())) timer.current = setTimeout(() => check(value), AUTO_CHECK_MS);
  };
  return { schedule, cancel };
}

/** A browser handoff shown in this dialog (L01); the handoff feature owns the header and the offer's lifetime. */
interface HandoffSlot {
  offer: HandoffOffer;
  /** Source line + queue count under the title. */
  header: ReactNode;
  /** The core dropped the offer (`app:handoff-expired`): `err.not_found` inline, Start disabled. */
  expired: boolean;
  /** `consumed`: `download_add` took the offer's context; otherwise the offer is discarded (Cancel, edited link). */
  release: (consumed: boolean) => void;
}

/**
 * Link text + probe: a prefilled link is checked at once, an edit drops the old result, a magnet switches dialogs.
 * A browser offer is never probed on open (R23); its `handoffId` rides only while the link is exactly its URL.
 */
function useLinkField(initialUrl: string, handoff?: HandoffSlot) {
  const replace = useAddDialog((s) => s.replace);
  const [url, setUrl] = useState(initialUrl);
  const { probe, run, reset } = useLinkProbe();
  const offer = handoff?.offer;
  useEffect(() => {
    const value = initialUrl.trim();
    if (value && !offer) void run(value);
  }, [initialUrl, offer, run]);
  const runCheck = async (value: string): Promise<LinkProbeResult | null> => {
    const link = value.trim();
    if (!link) return null;
    if (!isMagnet(link)) return run(link, link === offer?.url ? offer.id : undefined);
    replace(requestForText(link));
    handoff?.release(false);
    return null;
  };
  const auto = useAutoCheck((value) => void runCheck(value));
  const check = (value: string) => {
    auto.cancel();
    return runCheck(value);
  };
  const onChange = (value: string) => {
    setUrl(value);
    if (probe.status !== "idle") reset();
    auto.schedule(value);
  };
  const probed = probe.status === "ok" && probe.url === url.trim() ? probe.result : null;
  const linkedOffer = offer && url.trim() === offer.url ? offer : null;
  return { url, probe, probed, linkedOffer, onChange, check };
}

interface HttpDialogProps {
  initialUrl: string;
  onClose: () => void;
  handoff?: HandoffSlot;
}

/** Start: a probed link adds at once; a browser offer on its own URL probes with its `handoffId` first. */
function useHttpStart({ initialUrl, onClose, handoff }: HttpDialogProps) {
  const settings = useSettings();
  const field = useLinkField(initialUrl, handoff);
  const choice = useChannelChoice();
  const folder = useSuggestedDir(field.probed);
  // Close before release: the offer leaving the store must not read as expired in a last frame.
  const add = useAddSubmit(() => {
    onClose();
    handoff?.release(field.linkedOffer !== null);
  });
  const mirrors = useMirrorsField(add);
  // A browser offer probes and starts in one go, so its folder comes from that result, not from the last render.
  const start = ({ token, suggestedDir }: LinkProbeResult) => {
    if (!choice.valid || !settings) return;
    const saveDir = folder.picked ?? suggestedDir;
    const source = {
      kind: "http" as const,
      token,
      ...(mirrors.links.length > 0 && { mirrors: mirrors.links }),
    };
    void add.submit({ source, saveDir, channelIds: choice.channelIds });
  };
  const onSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (field.probe.status === "probing" || handoff?.expired) return;
    if (field.probed) return start(field.probed);
    if (!field.linkedOffer) return void field.check(field.url);
    if (!choice.valid) return;
    const result = await field.check(field.url);
    if (result) start(result);
  };
  const cancel = () => {
    onClose();
    handoff?.release(false);
  };
  const onLinkChange = (value: string) => {
    mirrors.dropReject();
    field.onChange(value);
  };
  return { field, choice, folder, mirrors, add, onLinkChange, onSubmit, cancel };
}

/**
 * HTTP dialog (T003): link → "Перевіряємо посилання…" → file, folder, channel chips → Start → `download_add`.
 * With a browser handoff (L01) it opens prefilled and sends nothing until the user presses Start or edits the link.
 */
export function HttpDialog(props: HttpDialogProps) {
  const { t } = useT();
  const { field, choice, folder, mirrors, add, onLinkChange, onSubmit, cancel } = useHttpStart(props);
  const { url, probe, probed, linkedOffer } = field;
  const probing = probe.status === "probing";
  const canStart = probed !== null || linkedOffer !== null;
  const expired = props.handoff?.expired === true;
  const title = t(props.handoff ? "handoff.title" : "add.http.title");
  return (
    <Modal open title={title} locked={add.busy} onClose={cancel}>
      <form noValidate onSubmit={(e) => void onSubmit(e)} className="flex min-h-0 flex-col">
        <ModalBody>
          {props.handoff?.header}
          <LinkField url={url} probe={probe} onChange={onLinkChange} onCheck={(v) => void field.check(v)} />
          <ProbeBody
            probe={probe}
            offer={linkedOffer}
            choice={choice}
            folder={folder}
            mirrors={mirrors}
            busy={add.busy || probing}
            onClose={cancel}
          />
          {expired ? <ErrorBanner error={EXPIRED} onLeave={cancel} /> : null}
          {add.error && !mirrors.reject && !expired ? (
            <ErrorBanner error={add.error} onLeave={cancel} />
          ) : null}
          {props.handoff ? <Help>{t("handoff.cancelNote")}</Help> : null}
        </ModalBody>
        <HttpFooter
          probing={probing}
          starts={canStart}
          canSubmit={!expired && (canStart ? choice.valid : url.trim() !== "")}
          busy={add.busy}
          onCancel={cancel}
        />
      </form>
    </Modal>
  );
}
