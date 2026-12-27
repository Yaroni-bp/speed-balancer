import type { ChannelId, DownloadDetails, DownloadLive, DownloadSummary } from "@contracts";
import { RotateCw, Upload } from "lucide-react";
import { Dialog } from "radix-ui";
import { Fragment, useEffect, useRef } from "react";
import { Progress } from "@/features/downloads/DownloadRow";
import { isUploading, shownError } from "@/features/downloads/model";
import { RemoveDialog, useRemoveConfirm } from "@/features/downloads/RemoveDialog";
import type { ChannelInfo } from "@/features/downloads/RowMeta";
import {
  type DownloadActions,
  useChannelInfo,
  useDownloadActions,
  useDownloadLive,
} from "@/features/downloads/use-download-actions";
import { useT } from "@/shared/i18n";
import { useAppStore, useScheduleStatus } from "@/shared/store";
import { Banner } from "@/shared/ui/banner";
import { Button } from "@/shared/ui/button";
import { ICON } from "@/shared/ui/icon";
import { SpeedValue } from "@/shared/ui/speed-value";
import { DrawerActions, DrawerHead } from "./DrawerHead";
import { FilesSection } from "./FilesSection";
import { MirrorsSection } from "./MirrorsSection";
import { progressLine } from "./model";
import { SegmentsSection } from "./SegmentsSection";
import { ChannelsSection, GeneralSection, PeersSection } from "./sections";
import { closeDetails, type DetailsTarget, useDetailsStore } from "./store";
import { useDownloadDetails, useFocusSubscription, useItemFocus } from "./use-details";

const BODY = "min-h-0 flex-1 overflow-y-auto overscroll-contain px-4 pb-5";
// Placeholder lines per section, matching the final layout (Загальне · Канали · Частини/Піри).
const SKELETON_SECTIONS = [
  { key: "general", lines: 4 },
  { key: "channels", lines: 3 },
  { key: "parts", lines: 3 },
] as const;
const SKELETON_LINE_START = 88;
const SKELETON_LINE_STEP = 9;

/** Origin row if still there; after a removal the row now at its index, else any row of the same list. */
function focusOrigin({ origin, list, index }: DetailsTarget) {
  if (origin?.isConnected) {
    origin.focus();
    return;
  }
  if (!list?.isConnected) return;
  const sameIndex = index ? list.querySelector<HTMLElement>(`:scope > li[data-index="${index}"]`) : null;
  (sameIndex ?? list.querySelector<HTMLElement>(":scope > li[tabindex]"))?.focus();
}

interface LiveProps {
  d: DownloadSummary;
  live: DownloadLive | undefined;
}

function SpeedEnd({ d, live }: LiveProps) {
  if (!live) return null;
  if (d.state === "downloading") return <SpeedValue bps={live.bps} />;
  if (!isUploading(d)) return null;
  return (
    <span className="inline-flex items-center gap-1">
      <Upload {...ICON} className="size-3.5 text-text-2" />
      <SpeedValue bps={live.upBps ?? 0} />
    </span>
  );
}

function ProgressBlock({ d, live, channels }: LiveProps & { channels: ReadonlyMap<ChannelId, ChannelInfo> }) {
  const tr = useT();
  const nextStartAt = useScheduleStatus()?.nextStartAt;
  const parts = progressLine({ d, live, tr, nextStartAt });
  const error = shownError(d);
  return (
    <section className="py-3.5">
      <div className="flex items-baseline gap-2 text-[13px] text-text-2">
        <span className="tabular min-w-0 flex-1">
          {parts.map((p, i) => (
            <Fragment key={p}>
              {i > 0 ? <span aria-hidden> · </span> : null}
              {p}
            </Fragment>
          ))}
        </span>
        <SpeedEnd d={d} live={live} />
      </div>
      {error ? <p className="m-0 mt-1.5 text-err-text text-sm">{tr.errorText(error)}</p> : null}
      {d.doneBytes > 0 || live ? <Progress d={d} live={live} channels={channels} /> : null}
    </section>
  );
}

function Skeleton() {
  const { t } = useT();
  return (
    <div className={BODY} aria-busy="true">
      <p role="status" className="sr-only">
        {t("drawer.loading")}
      </p>
      <section className="flex flex-col gap-2.5 py-3.5">
        <span className="skeleton h-3 w-3/5" />
        <span className="skeleton h-1 w-full" />
      </section>
      {SKELETON_SECTIONS.map(({ key, lines }) => (
        <section key={key} className="flex flex-col gap-3 border-line border-t py-3.5">
          <span className="skeleton h-3 w-[30%]" />
          {Array.from({ length: lines }, (_, i) => (
            <span
              // biome-ignore lint/suspicious/noArrayIndexKey: static placeholder lines, never reordered.
              key={i}
              className="skeleton h-2.5"
              style={{ width: `${SKELETON_LINE_START - i * SKELETON_LINE_STEP}%` }}
            />
          ))}
        </section>
      ))}
    </div>
  );
}

type BodyProps = LiveProps & { actions: DownloadActions };

interface ReadyProps extends BodyProps {
  details: DownloadDetails;
  /** `details` were fetched for an earlier download state. */
  stale: boolean;
}

function ReadyBody({ d, live, actions, details, stale }: ReadyProps) {
  const channels = useChannelInfo();
  const focus = useItemFocus(d.id);
  return (
    <div className={BODY}>
      <ProgressBlock d={d} live={live} channels={channels} />
      <GeneralSection d={d} details={details} actions={actions} />
      <ChannelsSection d={d} live={live} channels={channels} />
      {d.kind === "http" ? (
        <SegmentsSection
          d={d}
          live={live}
          segments={focus?.segments ?? null}
          savedRanges={details.doneRanges}
          savedStale={stale}
          channels={channels}
        />
      ) : (
        <PeersSection d={d} live={live} focus={focus} channels={channels} />
      )}
      <MirrorsSection mirrors={d.mirrors} />
      {details.files ? <FilesSection d={d} files={details.files} focus={focus} /> : null}
    </div>
  );
}

function DrawerBody(props: BodyProps) {
  const { t } = useT();
  const { load, retry } = useDownloadDetails(props.d);
  if (load.status === "loading") return <Skeleton />;
  if (load.status === "ready") {
    return <ReadyBody {...props} details={load.details} stale={load.forState !== props.d.state} />;
  }
  return (
    <div className={`${BODY} pt-4`}>
      <Banner
        tone="err"
        title={t("drawer.error.title")}
        actions={
          <Button size="sm" onClick={retry}>
            <RotateCw {...ICON} />
            {t("session.retry")}
          </Button>
        }
      >
        {t("drawer.error.body")}
      </Banner>
    </div>
  );
}

/** DESIGN §3 drawer: right 420 px over a scrim, focus trapped, Esc / scrim / × close, focus back to the row. */
function Drawer({ d, target }: { d: DownloadSummary; target: DetailsTarget }) {
  const close = useRef<HTMLButtonElement>(null);
  const live = useDownloadLive().get(d.id);
  const actions = useDownloadActions();
  const remove = useRemoveConfirm();
  useFocusSubscription(d.id);
  return (
    <Dialog.Root open onOpenChange={(open) => !open && closeDetails()}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-x-0 top-9 bottom-0 z-30 bg-scrim" />
        <Dialog.Content
          aria-describedby={undefined}
          onOpenAutoFocus={(e) => {
            e.preventDefault();
            close.current?.focus();
          }}
          onCloseAutoFocus={(e) => {
            e.preventDefault();
            focusOrigin(target);
          }}
          className="fixed top-9 right-0 bottom-0 z-30 flex w-(--sb-drawer-w) max-w-full flex-col border-line-strong border-l bg-overlay text-left text-text shadow-modal"
        >
          <DrawerHead d={d} live={live} closeRef={close} />
          <DrawerActions d={d} actions={actions} onRemove={remove.ask} />
          <DrawerBody d={d} live={live} actions={actions} />
        </Dialog.Content>
      </Dialog.Portal>
      <RemoveDialog request={remove.request} onClose={remove.close} />
    </Dialog.Root>
  );
}

/**
 * Mount once per page that lists downloads. Closes by itself when its item leaves the store (`download:removed`,
 * here or elsewhere) and when the page unmounts; `download_focus` follows the drawer's lifetime.
 */
export function DetailsHost() {
  const target = useDetailsStore((s) => s.open);
  const d = useAppStore((s) => (target ? s.downloads.find((x) => x.id === target.id) : undefined));
  useEffect(() => closeDetails, []);
  if (!target || !d) return null;
  return <Drawer key={target.id} d={d} target={target} />;
}
