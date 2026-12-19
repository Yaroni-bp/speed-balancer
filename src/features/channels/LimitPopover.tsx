import type { Channel } from "@contracts";
import type { LimitChange } from "@/features/speed-limit/model";
import { SpeedLimitPanel } from "@/features/speed-limit/SpeedLimitPopover";
import { type LimitEditor, useLimitEditor } from "@/features/speed-limit/use-limit-editor";
import { useT } from "@/shared/i18n";
import { invoke } from "@/shared/ipc";
import { useAppStore } from "@/shared/store";

/** `Channel.limitBps` editor (FR-054): off = null, so a channel turned off keeps no value (contract). */
export function useChannelLimit(channel: Channel): LimitEditor {
  const upsertChannel = useAppStore((s) => s.upsertChannel);
  const send = async (change: LimitChange) => {
    const bytesPerSec = change.enabled ? change.bytesPerSec : null;
    upsertChannel(await invoke("channel_set_limit", { id: channel.id, bytesPerSec }));
  };
  return useLimitEditor({ enabled: channel.limitBps !== null, bytesPerSec: channel.limitBps }, send);
}

/** Channel variant of the shared limit popover body: "для <канал>" + the "applies within 2 s" foot. */
export function ChannelLimitPanel({
  editor,
  titleId,
  sub,
}: {
  editor: LimitEditor;
  titleId: string;
  sub: string;
}) {
  const { t } = useT();
  return (
    <SpeedLimitPanel
      editor={editor}
      titleId={titleId}
      title={t("chlimit.title")}
      sub={sub}
      help={t("chlimit.help")}
      foot={editor.enabled && !editor.error ? t("chlimit.applied") : undefined}
    />
  );
}
