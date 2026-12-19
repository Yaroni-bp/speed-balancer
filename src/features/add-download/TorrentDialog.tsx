import type { AppError, ErrorCode, TorrentMeta, TorrentSource } from "@contracts";
import { ArrowRight, Download, File, Folder, Magnet } from "lucide-react";
import type { FormEvent } from "react";
import { navigate } from "@/app/router";
import { SuggestedFolderField, useSuggestedDir } from "@/features/categories/SuggestedFolder";
import { useT } from "@/shared/i18n";
import { formatBytes } from "@/shared/lib/format";
import { useSettings } from "@/shared/store";
import { Badge } from "@/shared/ui/badge";
import { Banner } from "@/shared/ui/banner";
import { Button } from "@/shared/ui/button";
import { ErrorNote, Field, Help } from "@/shared/ui/field";
import { ICON } from "@/shared/ui/icon";
import { Modal, ModalBody, ModalFooter } from "@/shared/ui/modal";
import { ChannelChips, useChannelChoice } from "./ChannelChips";
import { ErrorBanner } from "./ErrorBanner";
import { FileList, useFileSelection } from "./FileList";
import { baseName } from "./model";
import { FileBlock, FileSkeleton } from "./parts";
import { replaceTorrentFile } from "./pickers";
import { type AddSubmit, useAddSubmit, useTorrentInspect } from "./use-add-commands";

// These end the flow: nothing was added, the dialog only explains and offers the way out.
const TERMINAL: ReadonlySet<ErrorCode> = new Set<ErrorCode>(["invalid_torrent", "already_exists"]);

function SourceLine({ source }: { source: TorrentSource }) {
  const { t } = useT();
  const magnet = source.kind === "magnet";
  const Icon = magnet ? Magnet : File;
  const text = magnet ? source.uri : baseName(source.path);
  return (
    <div className="-mt-1 flex min-w-0 items-center gap-2 text-sm text-text-2">
      <Icon {...ICON} className="size-4 shrink-0 text-text-3" />
      <span className="shrink-0 font-medium">
        {t(magnet ? "add.torrent.source.magnet" : "add.torrent.source.file")}
      </span>
      <span title={magnet ? source.uri : source.path} className="min-w-0 truncate">
        {text}
      </span>
    </div>
  );
}

function CancelButton({ onClose, disabled = false }: { onClose: () => void; disabled?: boolean }) {
  const { t } = useT();
  return (
    <Button variant="ghost" disabled={disabled} onClick={onClose}>
      {t("dialog.cancel")}
    </Button>
  );
}

function StartButton({ disabled, busy = false }: { disabled: boolean; busy?: boolean }) {
  const { t } = useT();
  return (
    <Button type="submit" variant="primary" disabled={disabled || busy} aria-busy={busy || undefined}>
      <Download {...ICON} />
      {t("add.start")}
    </Button>
  );
}

function FetchingView({ source, onClose }: { source: TorrentSource; onClose: () => void }) {
  const { t } = useT();
  return (
    <>
      <ModalBody>
        <SourceLine source={source} />
        <div role="status" className="flex flex-col items-start gap-2">
          <Badge tone="info">{t("state.metadata")}</Badge>
          <Help>{t("add.torrent.fetching.hint")}</Help>
        </div>
        <FileSkeleton />
      </ModalBody>
      <ModalFooter>
        <CancelButton onClose={onClose} />
        <StartButton disabled />
      </ModalFooter>
    </>
  );
}

/** The way out of a terminal error: another .torrent file, or the list that already has this one. */
function TerminalAction({ code, onClose }: { code: ErrorCode; onClose: () => void }) {
  const { t } = useT();
  const toList = () => {
    onClose();
    navigate("downloads");
  };
  if (code === "invalid_torrent")
    return (
      <Button variant="primary" onClick={replaceTorrentFile}>
        <Folder {...ICON} />
        {t("add.torrent.pickOther")}
      </Button>
    );
  if (code !== "already_exists") return null;
  return (
    <Button variant="primary" onClick={toList}>
      {t("add.torrent.goToList")}
      <ArrowRight {...ICON} />
    </Button>
  );
}

function TerminalView({
  source,
  error,
  onClose,
}: {
  source: TorrentSource;
  error: AppError;
  onClose: () => void;
}) {
  const { t, errorText } = useT();
  const exists = error.code === "already_exists";
  return (
    <>
      <ModalBody>
        <SourceLine source={source} />
        {TERMINAL.has(error.code) ? (
          <Banner tone={exists ? "info" : "err"} title={errorText(error)} />
        ) : (
          <ErrorBanner error={error} onLeave={onClose} />
        )}
      </ModalBody>
      <ModalFooter>
        <Button variant={TERMINAL.has(error.code) ? "ghost" : "secondary"} onClick={onClose}>
          {t("dialog.closeBtn")}
        </Button>
        <TerminalAction code={error.code} onClose={onClose} />
      </ModalFooter>
    </>
  );
}

interface ReadyProps {
  source: TorrentSource;
  meta: TorrentMeta;
  add: AddSubmit;
  onClose: () => void;
}

function ReadyView({ source, meta, add, onClose }: ReadyProps) {
  const { t, lang } = useT();
  const settings = useSettings();
  const selection = useFileSelection(meta.files);
  const choice = useChannelChoice();
  const folder = useSuggestedDir(meta);
  const noFiles = selection.selected.size === 0;
  const onSubmit = (e: FormEvent) => {
    e.preventDefault();
    if (noFiles || !choice.valid || !settings) return;
    const fileIndexes = meta.files.filter((f) => selection.selected.has(f.index)).map((f) => f.index);
    const req = { kind: "torrent" as const, token: meta.token, fileIndexes };
    void add.submit({ source: req, saveDir: folder.path, channelIds: choice.channelIds });
  };
  const summary = t("add.torrent.meta", { size: formatBytes(meta.sizeBytes, lang), n: meta.files.length });
  return (
    <form noValidate onSubmit={onSubmit} className="flex min-h-0 flex-col">
      <ModalBody>
        <SourceLine source={source} />
        <FileBlock icon={Magnet} name={meta.name} meta={<span className="tabular">{summary}</span>} />
        <Field label={t("add.torrent.files.label")}>
          <FileList files={meta.files} selection={selection} />
          {noFiles ? <ErrorNote>{t("add.torrent.files.none")}</ErrorNote> : null}
        </Field>
        <SuggestedFolderField folder={folder} suggestion={meta} disabled={add.busy} torrent />
        <ChannelChips choice={choice} disabled={add.busy} onLeave={onClose} />
        <Help>{t("add.torrent.releaseNote")}</Help>
        {add.error ? <ErrorBanner error={add.error} onLeave={onClose} /> : null}
      </ModalBody>
      <ModalFooter>
        <CancelButton onClose={onClose} disabled={add.busy} />
        <StartButton disabled={noFiles || !choice.valid} busy={add.busy} />
      </ModalFooter>
    </form>
  );
}

/** Torrent dialog (T003): "Отримуємо метадані…" + Cancel → name, size, files → `download_add { kind: "torrent" }`. */
export function TorrentDialog({ source, onClose }: { source: TorrentSource; onClose: () => void }) {
  const { t } = useT();
  const inspect = useTorrentInspect(source);
  const add = useAddSubmit(onClose);
  const addTerminal = add.error && TERMINAL.has(add.error.code) ? add.error : null;
  const error = inspect.status === "error" ? inspect.error : addTerminal;
  let view = <FetchingView source={source} onClose={onClose} />;
  if (error) view = <TerminalView source={source} error={error} onClose={onClose} />;
  else if (inspect.status === "ok")
    view = <ReadyView source={source} meta={inspect.meta} add={add} onClose={onClose} />;
  return (
    <Modal open title={t("add.torrent.title")} locked={add.busy} onClose={onClose}>
      {view}
    </Modal>
  );
}
