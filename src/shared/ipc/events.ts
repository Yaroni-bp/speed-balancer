import type { EventName, Events } from "@contracts";
import { getBackend, type Unlisten } from "./backend";

/** Typed core → UI event subscription. Resolves to the unsubscribe function. */
export async function listen<E extends EventName>(
  event: E,
  cb: (payload: Events[E]) => void,
): Promise<Unlisten> {
  const backend = await getBackend();
  return backend.listen(event, cb);
}
