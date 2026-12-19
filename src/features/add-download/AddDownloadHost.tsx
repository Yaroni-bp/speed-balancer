import { HandoffDialog } from "@/features/handoff/HandoffDialog";
import { useHandoffOffers } from "@/features/handoff/offers";
import { useBoot } from "@/shared/store";
import { DropOverlay } from "./DropOverlay";
import { HttpDialog } from "./HttpDialog";
import { useAddDialog } from "./store";
import { TorrentDialog } from "./TorrentDialog";
import { useDropTarget } from "./use-drop-target";
import { useGlobalPaste, useIncoming } from "./use-global-entry";

/**
 * Window-wide add entry points (mounted once in the shell): Ctrl+V outside text fields, drag-and-drop,
 * `app:incoming` / `Bootstrap.incoming`, browser handoffs, and the one dialog they open. Active only after bootstrap.
 */
export function AddDownloadHost() {
  const ready = useBoot().status === "ready";
  const { current, seq, close } = useAddDialog();
  useGlobalPaste(ready);
  useIncoming(ready);
  useHandoffOffers(ready);
  const drop = useDropTarget(ready);
  return (
    <>
      <DropOverlay state={drop} />
      {current?.kind === "http" ? <HttpDialog key={seq} initialUrl={current.url} onClose={close} /> : null}
      {current?.kind === "torrent" ? (
        <TorrentDialog key={seq} source={current.source} onClose={close} />
      ) : null}
      {current?.kind === "handoff" ? <HandoffDialog key={seq} offer={current.offer} onClose={close} /> : null}
    </>
  );
}
