import type { AppError } from "@contracts";
import { toAppError } from "@/shared/ipc";
import { useAppStore } from "@/shared/store";

type Picker = () => Promise<string | null>;

const toAlerts = (error: AppError): void => useAppStore.getState().reportError(error);

/**
 * Runs a native picker; cancel does nothing. A failure of the picker or of `onPicked` goes to `onError`:
 * the row's inline error, or by default the alert toasts for callers with no inline place.
 */
export async function runPicker(
  picker: Picker,
  onPicked: (path: string) => void | Promise<void>,
  onError: (error: AppError) => void = toAlerts,
): Promise<void> {
  try {
    const path = await picker();
    if (path !== null) await onPicked(path);
  } catch (err) {
    onError(toAppError(err));
  }
}
