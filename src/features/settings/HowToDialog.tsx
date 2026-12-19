import { Check, Copy, Folder, Info, type LucideIcon, RotateCcw } from "lucide-react";
import { useId, useState } from "react";
import { type MessageKey, useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { useBrowserStatus } from "@/shared/store";
import { Banner } from "@/shared/ui/banner";
import { Button } from "@/shared/ui/button";
import { ErrorNote, InputBox, inputClass } from "@/shared/ui/field";
import { ICON } from "@/shared/ui/icon";
import { Modal, ModalBody, ModalFooter } from "@/shared/ui/modal";
import { Segmented } from "@/shared/ui/segmented";
import { SmallIconButton } from "@/shared/ui/small-icon-button";
import { useCopyPath } from "./use-copy-path";
import { type ExtensionBuild, useOpenExtensionFolder } from "./use-open-extension-folder";

type Browser = "chrome" | "edge" | "firefox";

const BROWSERS: Browser[] = ["chrome", "edge", "firefox"];

// Chromium: steps 1–2 name the browser's own page and switch; loading the folder is the same in both.
const STEPS: Record<Browser, MessageKey[]> = {
  chrome: ["howto.chrome.1", "howto.chrome.2", "howto.step.3", "howto.step.4", "howto.step.5"],
  edge: ["howto.edge.1", "howto.edge.2", "howto.step.3", "howto.step.4", "howto.step.5"],
  firefox: ["howto.firefox.1", "howto.firefox.2", "howto.firefox.3", "howto.firefox.4", "howto.step.5"],
};

// Step 3 is where "тимчасовий" first appears, so the restart note sits under it, above the fold at 860 x 600 (R2).
const STEP_NOTE: Partial<Record<MessageKey, MessageKey>> = { "howto.firefox.3": "howto.firefox.temp" };

// The about: page can't be opened by a link, so the step shows it in a chip with its own Copy (design iter-4 §13).
const URL_STEP: MessageKey = "howto.firefox.2";
const URL_SLOT = "\u0000";

function buildOf(browser: Browser): ExtensionBuild {
  return browser === "firefox" ? "firefox" : "chromium";
}

/** "In Firefox, open [about:debugging… ⧉] — paste it…": the address in a neutral chip with "Копіювати адресу". */
function UrlStep() {
  const { t, errorText } = useT();
  const clip = useCopyPath();
  const url = t("howto.firefox.url");
  const [before, after] = t(URL_STEP, { url: URL_SLOT }).split(URL_SLOT);
  return (
    <>
      {before}
      <span className="mx-0.5 inline-flex h-[26px] max-w-full items-center gap-0.5 rounded-xs bg-kbd pr-0.5 pl-2 align-middle font-[550] text-[13px] text-text shadow-[inset_0_0_0_1px_var(--sb-line)]">
        <span className="[overflow-wrap:anywhere]">{url}</span>
        <SmallIconButton label={t("howto.firefox.copyUrl")} onClick={() => clip.copy(url)}>
          {clip.copied ? <Check {...ICON} /> : <Copy {...ICON} />}
        </SmallIconButton>
      </span>
      {after}
      {clip.error ? <ErrorNote>{errorText(clip.error)}</ErrorNote> : null}
      <span role="status" className="sr-only">
        {clip.copied ? t("drawer.copied") : ""}
      </span>
    </>
  );
}

/** Second line under a step's text, indented to the text, not the number. */
function StepNote({ text }: { text: string }) {
  return (
    <span className="mt-1 flex items-start gap-1.5 text-[12.5px] text-text-2 leading-[1.45]">
      <RotateCcw {...ICON} className="mt-[2px] size-3.5 shrink-0" />
      <span>{text}</span>
    </span>
  );
}

function Steps({ browser }: { browser: Browser }) {
  const { t } = useT();
  return (
    <ol className="m-0 flex list-none flex-col gap-2.5 p-0">
      {STEPS[browser].map((key, i) => {
        const note = STEP_NOTE[key];
        return (
          <li key={key} className="grid grid-cols-[24px_minmax(0,1fr)] gap-2.5 text-[14px] leading-normal">
            <span
              aria-hidden
              className="grid size-6 place-items-center rounded-full bg-raised font-semibold text-text-2 text-xs tabular"
            >
              {i + 1}
            </span>
            <div className="pt-0.5">
              {key === URL_STEP ? <UrlStep /> : t(key)}
              {note ? <StepNote text={t(note)} /> : null}
            </div>
          </li>
        );
      })}
    </ol>
  );
}

/** Read-only extension folder + "Копіювати"; a missing folder (`extensionDirs[build]` null) disables Copy. */
function PathField({ path }: { path: string | null }) {
  const { t, errorText } = useT();
  const clip = useCopyPath();
  const id = useId();
  const noteId = `${id}-note`;
  let note: string | null = null;
  if (path === null) note = t("err.file_missing");
  else if (clip.error) note = errorText(clip.error);
  return (
    <div className="flex flex-col gap-1.5">
      <label htmlFor={id} className="font-medium text-sm">
        {t("howto.path")}
      </label>
      <div className="flex items-center gap-2 max-[560px]:flex-col max-[560px]:items-stretch">
        <div className="min-w-0 flex-1">
          <InputBox icon={Folder}>
            <input
              id={id}
              readOnly
              value={path ?? ""}
              title={path ?? undefined}
              aria-describedby={note ? noteId : undefined}
              aria-invalid={note !== null || undefined}
              // Truncated from the left like the sort editor, so "…\extension\firefox" stays visible (R2).
              className={cn(inputClass(note !== null, "h-[34px]"), "pr-3 text-left [direction:rtl]")}
            />
          </InputBox>
        </div>
        <Button disabled={path === null} onClick={() => path && clip.copy(path)}>
          {clip.copied ? <Check {...ICON} /> : <Copy {...ICON} />}
          {t(clip.copied ? "drawer.copied" : "drawer.copy")}
        </Button>
      </div>
      {note ? <ErrorNote id={noteId}>{note}</ErrorNote> : null}
      <span role="status" className="sr-only">
        {clip.copied ? t("drawer.copied") : ""}
      </span>
    </div>
  );
}

function Note({ icon: Icon, children }: { icon: LucideIcon; children: string }) {
  return (
    <p className="m-0 flex items-start gap-2 text-sm text-text-2 leading-normal">
      <Icon {...ICON} className="mt-[3px] size-3.5 shrink-0" />
      <span>{children}</span>
    </p>
  );
}

/** Chromium: the dev-mode warning. Firefox: keeping the add-on needs signing (the restart note is under step 3). */
function Notes({ browser }: { browser: Browser }) {
  const { t } = useT();
  if (browser !== "firefox") return <p className="m-0 text-sm text-text-2">{t("howto.devNote")}</p>;
  return <Note icon={Info}>{t("howto.firefox.signing")}</Note>;
}

/** "Як встановити розширення" (DESIGN §3 How-to dialog): five steps per browser, folder path, "Відкрити папку". */
export function HowToDialog({ onClose }: { onClose: () => void }) {
  const { t, errorText } = useT();
  const [browser, setBrowser] = useState<Browser>("chrome");
  const browsers = BROWSERS.map((b) => ({ value: b, label: t(`howto.${b}`) }));
  const build = buildOf(browser);
  const folder = useOpenExtensionFolder(build);
  const path = useBrowserStatus()?.extensionDirs[build] ?? null;
  return (
    <Modal open title={t("howto.title")} onClose={onClose}>
      <ModalBody>
        <Segmented
          legend={t("howto.browser")}
          labelHidden
          size="sm"
          className="min-w-[300px] self-start max-[400px]:min-w-0 max-[400px]:self-stretch"
          options={browsers}
          value={browser}
          onChange={setBrowser}
        />
        <Steps browser={browser} />
        <PathField key={build} path={path} />
        <Notes browser={browser} />
        {folder.error ? <Banner tone="err" compact title={errorText(folder.error)} /> : null}
      </ModalBody>
      <ModalFooter>
        <Button variant="ghost" onClick={onClose}>
          {t("dialog.closeBtn")}
        </Button>
        <Button
          variant="primary"
          disabled={folder.opening}
          aria-busy={folder.opening || undefined}
          onClick={folder.open}
        >
          <Folder {...ICON} />
          {t("settings.ext.openFolder")}
        </Button>
      </ModalFooter>
    </Modal>
  );
}
