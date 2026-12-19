import type { Channel } from "@contracts";
import { Info, Network } from "lucide-react";
import { useMemo } from "react";
import { routeHref } from "@/app/router";
import { useT } from "@/shared/i18n";
import { channelColour } from "@/shared/lib/channel-color";
import { isStandbyChannel } from "@/shared/lib/standby";
import { useChannels, useSession } from "@/shared/store";
import { Banner } from "@/shared/ui/banner";
import { TABLE_HEAD } from "@/shared/ui/classes";
import { Panel, PanelLink } from "@/shared/ui/panel";
import { ChannelRow, RECEIVED_COL, SHARE_COL } from "./ChannelRow";
import { useChannelLive } from "./use-channel-live";
import { useChannelSelect } from "./use-channel-select";

/** Unique pairs of channels that share one public IP (FR-005), named for the banner. */
function sameRouterPairs(channels: Channel[]): [string, string][] {
  const byId = new Map(channels.map((c) => [c.id, c]));
  const pairs = new Map<string, [string, string]>();
  // Lists need not be symmetric (they name other *selected* channels), so dedupe by an order-free key.
  for (const channel of channels) {
    for (const otherId of channel.sameRouterAs) {
      const other = byId.get(otherId);
      const key = [channel.id, otherId].sort().join("|");
      if (other && !pairs.has(key)) pairs.set(key, [channel.name, other.name]);
    }
  }
  return [...pairs.values()];
}

/** Every selected channel is a backup: one calm note under the table (DESIGN §3), never warn. */
function NoMainNote() {
  const { t } = useT();
  return (
    <p className="m-0 flex items-start gap-2 border-line border-t px-4 py-3 text-sm text-text-2 leading-normal">
      <Info aria-hidden className="mt-0.5 size-3.5 shrink-0 text-info-text" strokeWidth={1.6} />
      <span>
        <b className="font-medium text-text">{t("channel.noMain.title")}</b> {t("channel.noMain.body")}
      </span>
    </p>
  );
}

function TableHead() {
  const { t } = useT();
  return (
    <thead>
      <tr>
        <th scope="col" className="w-11 pl-4">
          <span className="sr-only">{t("col.select")}</span>
        </th>
        <th scope="col" className={TABLE_HEAD}>
          {t("col.channel")}
        </th>
        <th scope="col" className={`${TABLE_HEAD} w-[132px]`}>
          {t("col.state")}
        </th>
        <th scope="col" className={`${TABLE_HEAD} w-[110px] text-right`}>
          {t("col.speed")}
        </th>
        <th scope="col" className={`${TABLE_HEAD} ${SHARE_COL}`}>
          {t("col.share")}
        </th>
        <th scope="col" className={`${TABLE_HEAD} ${RECEIVED_COL} text-right`}>
          {t("col.received")}
        </th>
        <th scope="col" className="w-12">
          <span className="sr-only">{t("col.actions")}</span>
        </th>
      </tr>
    </thead>
  );
}

/** Fewer than two channels: nothing to combine yet; detection is automatic, so no button (T002). */
function FewChannelsCard({ count }: { count: number }) {
  const { t } = useT();
  return (
    <div className="flex items-start gap-4 border-line border-t px-4 pt-4 pb-5">
      <span className="grid size-12 shrink-0 place-items-center rounded-md bg-raised text-text-2">
        <Network aria-hidden className="size-6" strokeWidth={1.6} />
      </span>
      <div className="flex min-w-0 flex-col gap-1">
        {count === 1 ? (
          <>
            <h3 className="m-0 font-semibold text-base">{t("channels.empty.title")}</h3>
            <p className="m-0 max-w-[560px] text-text-2">{t("channels.empty.body")}</p>
          </>
        ) : null}
        <p className="m-0 text-sm text-text-3">{t("channels.empty.hint")}</p>
      </div>
    </div>
  );
}

/** "4 з 4 обрано": the Огляд panel meta and the start of the Канали page sub. */
export function useSelectedMeta(): string {
  const { t } = useT();
  const channels = useChannels();
  const selected = channels.filter((c) => c.selected).length;
  return t("channels.meta", { selected, total: channels.length });
}

/**
 * Channel table panel. On Огляд (`overview`) it has the titled header with the count and "Усі канали"; on the Канали
 * page the h1 names it and the count sits in the page sub, so no panel title (DESIGN §4 templates).
 */
export function ChannelsPanel({ overview = false }: { overview?: boolean }) {
  const { t } = useT();
  const channels = useChannels();
  const session = useSession();
  const live = useChannelLive();
  const { pending, toggle } = useChannelSelect();
  const pairs = useMemo(() => sameRouterPairs(channels), [channels]);
  const meta = useSelectedMeta();

  return (
    <Panel
      title={overview ? t("channels.title") : undefined}
      meta={meta}
      end={<PanelLink href={routeHref("channels")}>{t("channels.all")}</PanelLink>}
    >
      <table className="w-full table-fixed border-collapse">
        <TableHead />
        <tbody>
          {channels.map((channel) => (
            <ChannelRow
              key={channel.id}
              channel={channel}
              colour={channelColour(channel.colorIndex)}
              live={live.get(channel.id)}
              pending={pending.has(channel.id)}
              standby={isStandbyChannel(channel, session)}
              onToggle={toggle}
            />
          ))}
        </tbody>
      </table>
      {session?.noMainChannel ? <NoMainNote /> : null}
      {channels.length < 2 ? <FewChannelsCard count={channels.length} /> : null}
      {pairs.length > 0 ? (
        <div className="flex flex-col gap-2 border-line border-t p-4">
          {pairs.map(([a, b]) => (
            <Banner key={`${a}|${b}`} tone="warn" title={t("channel.sameRouter.title")}>
              {t("channel.sameRouter.body", { a, b })}
            </Banner>
          ))}
        </div>
      ) : null}
    </Panel>
  );
}
