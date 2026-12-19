import type { CSSProperties } from "react";
import { useT } from "@/shared/i18n";
import { channelColour } from "@/shared/lib/channel-color";
import type { StatsChannel } from "./model";

/** Same 45° stripe as the chart's SVG pattern: channel colour over a 30 % tint of it (DESIGN §2.1 slot 9+). */
function swatchStyle(colour: string, hatch: boolean): CSSProperties {
  if (!hatch) return { background: colour };
  return {
    background: `repeating-linear-gradient(135deg, ${colour} 0 2px, transparent 2px 4px), color-mix(in srgb, ${colour} 30%, transparent)`,
    boxShadow: `inset 0 0 0 1px ${colour}`,
  };
}

/** 10 px channel colour chip next to a channel name (legend, readout, totals table). */
export function Swatch({ channel }: { channel: StatsChannel }) {
  const { t } = useT();
  return (
    <span
      aria-hidden
      title={channel.hatch ? t("stats.pattern.tip") : undefined}
      className="size-2.5 shrink-0 rounded-[3px]"
      style={swatchStyle(channelColour(channel.colorIndex), channel.hatch)}
    />
  );
}

/** "(не підключено)" after a disconnected channel's last known name. */
export function NotConnected() {
  const { t } = useT();
  return (
    <span title={t("stats.notConnected.tip")} className="whitespace-nowrap text-text-2">
      {t("stats.notConnected")}
    </span>
  );
}
