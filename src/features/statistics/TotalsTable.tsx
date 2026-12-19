import type { UsageValue } from "@contracts";
import type { ReactNode } from "react";
import { useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { TABLE_HEAD } from "@/shared/ui/classes";
import { Panel } from "@/shared/ui/panel";
import { BytesValue } from "@/shared/ui/speed-value";
import type { StatsChannel } from "./model";
import { NotConnected, Swatch } from "./Swatch";

const NUM_COL = "w-[160px] px-3 text-right max-[999px]:w-[120px]";

function ChannelRow({ channel, total }: { channel: StatsChannel; total: UsageValue | undefined }) {
  return (
    <tr className="h-10 border-line border-t">
      <td className="py-0 pr-3 pl-4">
        <span className="flex min-w-0 max-w-[560px] items-center gap-2.5">
          <Swatch channel={channel} />
          <span title={channel.name} className={cn("min-w-0 truncate", !channel.connected && "text-text-2")}>
            {channel.name}
          </span>
          {channel.connected ? null : <NotConnected />}
        </span>
      </td>
      <td className={NUM_COL}>
        <BytesValue bytes={total?.downBytes ?? 0} />
      </td>
      <td className={cn(NUM_COL, "pr-4")}>
        <BytesValue bytes={total?.upBytes ?? 0} />
      </td>
    </tr>
  );
}

interface TotalsTableProps {
  channels: StatsChannel[];
  /** Same order as `channels` (contract). */
  totals: UsageValue[];
  /** Panel foot action (Clear statistics). */
  action: ReactNode;
}

/** Totals for the range (DESIGN §3 Statistics): every channel of the response, the accessible data source. */
export function TotalsTable({ channels, totals, action }: TotalsTableProps) {
  const { t } = useT();
  const down = totals.reduce((a, v) => a + v.downBytes, 0);
  const up = totals.reduce((a, v) => a + v.upBytes, 0);
  return (
    <Panel title={t("stats.table.title")}>
      <table className="w-full table-fixed border-collapse">
        <thead>
          <tr>
            <th scope="col" className={cn(TABLE_HEAD, "pl-4")}>
              {t("col.channel")}
            </th>
            <th scope="col" className={cn(TABLE_HEAD, NUM_COL)}>
              {t("stats.col.down")}
            </th>
            <th scope="col" className={cn(TABLE_HEAD, NUM_COL, "pr-4")}>
              {t("stats.col.up")}
            </th>
          </tr>
        </thead>
        <tbody>
          {channels.map((channel, i) => (
            <ChannelRow key={channel.id} channel={channel} total={totals[i]} />
          ))}
        </tbody>
        <tfoot>
          <tr className="h-10 border-line-strong border-t font-[550]">
            <th scope="row" className="py-0 pr-3 pl-4 text-left font-[550]">
              {t("stats.row.total")}
            </th>
            <td className={NUM_COL}>
              <BytesValue bytes={down} />
            </td>
            <td className={cn(NUM_COL, "pr-4")}>
              <BytesValue bytes={up} />
            </td>
          </tr>
        </tfoot>
      </table>
      <div className="flex flex-wrap items-center justify-between gap-4 border-line border-t px-4 py-3">
        <p className="m-0 text-sm text-text-2">{t("stats.retention")}</p>
        {action}
      </div>
    </Panel>
  );
}
