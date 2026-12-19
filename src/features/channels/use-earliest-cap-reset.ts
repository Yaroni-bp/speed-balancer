import { useLanguage } from "@/shared/i18n";
import { useAppStore } from "@/shared/store";
import { capDate, earliestCapReset } from "./cap-model";

/** Local date of the earliest reset among selected capped channels; the selector yields a number, so rows re-render only on change. */
export function useEarliestCapReset(): string | null {
  const lang = useLanguage();
  const at = useAppStore((s) => earliestCapReset(s.channels));
  return at === null ? null : capDate(at, lang);
}
