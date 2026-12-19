import type { Categories, CategoryId, CategorySettings } from "@contracts";
import { invoke } from "@/shared/ipc";
import { type SaveState, useSaveCommand } from "@/shared/lib/use-save-command";
import { useAppStore } from "@/shared/store";

type CategoriesChange = (current: Categories) => Categories;

// `settings_update` replaces `categories` whole: saves run one after another and each one starts from the
// latest stored value, so the switch and the 7 rows never overwrite each other's change.
let queue: Promise<unknown> = Promise.resolve();

async function saveNow(change: CategoriesChange): Promise<void> {
  const { settings, setSettings } = useAppStore.getState();
  if (!settings) return;
  setSettings(await invoke("settings_update", { categories: change(settings.categories) }));
}

function enqueue(change: CategoriesChange): Promise<void> {
  const run = queue.then(() => saveNow(change));
  queue = run.catch(() => undefined);
  return run;
}

/** One control's save of the categories block ("Збережено" for 2 s, its own error); `onSaved` runs only on success. */
export function useSaveCategories(onSaved?: () => void): SaveState<CategoriesChange> {
  return useSaveCommand(async (change: CategoriesChange) => {
    await enqueue(change);
    onSaved?.();
  });
}

/** The whole value with one category's settings changed. */
export const withItem =
  (id: CategoryId, patch: Partial<CategorySettings>): CategoriesChange =>
  (current) => ({ ...current, items: { ...current.items, [id]: { ...current.items[id], ...patch } } });
