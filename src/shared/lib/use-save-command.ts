import type { AppError } from "@contracts";
import { useState } from "react";
import { toAppError } from "@/shared/ipc";
import { useFlash } from "./use-flash";

export interface SaveState<Req> {
  save: (req: Req) => Promise<void>;
  pending: boolean;
  saved: boolean;
  error: AppError | null;
}

/**
 * One row's save command: one call at a time, "Збережено" for 2 s, the error kept for the row.
 * `call` hands the core's answer to the store, so the controls never keep a local copy (a failure reverts by itself).
 */
export function useSaveCommand<Req>(call: (req: Req) => Promise<void>): SaveState<Req> {
  const [pending, setPending] = useState(false);
  const saved = useFlash();
  const [error, setError] = useState<AppError | null>(null);

  const save = async (req: Req) => {
    if (pending) return;
    setPending(true);
    setError(null);
    saved.hold();
    try {
      await call(req);
      saved.flash();
    } catch (err) {
      saved.hide();
      setError(toAppError(err));
    } finally {
      setPending(false);
    }
  };

  return { save, pending, saved: saved.on, error };
}
