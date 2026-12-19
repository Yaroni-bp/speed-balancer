import type { HandoffId, HandoffOffer } from "@contracts";
import { useEffect, useRef } from "react";
import { useAddDialog } from "@/features/add-download/store";
import { invoke } from "@/shared/ipc";
import { useAppStore, useHandoffs } from "@/shared/store";

/** Drops an offer here and in the core (its in-memory cookies go with it). */
export function discardOffer(id: HandoffId): void {
  useAppStore.getState().removeHandoff(id);
  // Fire-and-forget: an unknown id is Ok, and the core's 30-min TTL drops anything a failed call leaves behind.
  invoke("handoff_discard", { id }).catch(() => undefined);
}

/** The core already moved the offer into the new download (`download_add`); only the UI copy goes. */
export function consumeOffer(id: HandoffId): void {
  useAppStore.getState().removeHandoff(id);
}

/** Magnets carry no browser context: the torrent dialog takes the URI and the offer is discarded (ARCH §15.7). */
function openOffer(offer: HandoffOffer): void {
  const { open } = useAddDialog.getState();
  if (offer.kind === "url") {
    open({ kind: "handoff", offer });
    return;
  }
  open({ kind: "torrent", source: { kind: "magnet", uri: offer.url } });
  discardOffer(offer.id);
}

/**
 * `Bootstrap.handoffs` and `app:handoff` queue one confirm dialog each, oldest first, behind any open dialog.
 * Opening sends no request (R23); the ref keeps a StrictMode re-run or a store update from queueing twice.
 * An offer that left the store (`app:handoff-expired`) while still waiting is dropped from the dialog queue.
 */
export function useHandoffOffers(enabled: boolean): void {
  const handoffs = useHandoffs();
  const queued = useRef(new Set<HandoffId>());
  useEffect(() => {
    if (!enabled) return;
    useAddDialog.getState().dropHandoffs((id) => handoffs.some((h) => h.id === id));
    for (const offer of handoffs) {
      if (queued.current.has(offer.id)) continue;
      queued.current.add(offer.id);
      openOffer(offer);
    }
  }, [enabled, handoffs]);
}
