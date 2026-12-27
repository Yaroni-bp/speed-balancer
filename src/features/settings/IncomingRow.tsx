import type { Settings, TorrentIncoming, TorrentIncomingState } from "@contracts";
import { type MessageKey, useT } from "@/shared/i18n";
import { useTorrentIncoming } from "@/shared/store";
import { SwitchRow } from "./SwitchRow";

const STATE_KEYS: Record<TorrentIncomingState, MessageKey> = {
  off: "settings.incoming.applying",
  waiting: "settings.incoming.waiting",
  listening: "settings.incoming.listening",
  systemWide: "settings.incoming.systemWide",
  portBusy: "settings.incoming.portBusy",
  failed: "settings.incoming.failed",
};

function StateLine({ incoming: { state, port } }: { incoming: TorrentIncoming }) {
  const { t } = useT();
  // A string, so the port gets no digit grouping; the copy also reads well without it.
  const params = port === null ? undefined : { port: String(port) };
  return (
    <p role="status" className="m-0 text-sm text-text-2">
      {t(STATE_KEYS[state], params)}
    </p>
  );
}

/** Incoming torrent connections (FR-078): applies at once; while on, the state line sits under the switch. */
export function IncomingRow({ settings }: { settings: Settings }) {
  const { t } = useT();
  const incoming = useTorrentIncoming();
  return (
    <SwitchRow
      label={t("settings.incoming")}
      help={t("settings.incoming.help")}
      checked={settings.torrentIncoming}
      toPatch={(torrentIncoming) => ({ torrentIncoming })}
      note={settings.torrentIncoming && incoming ? <StateLine incoming={incoming} /> : null}
    />
  );
}
