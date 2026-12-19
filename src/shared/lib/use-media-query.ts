import { useCallback, useSyncExternalStore } from "react";

function useMediaQuery(query: string): boolean {
  const subscribe = useCallback(
    (onChange: () => void) => {
      const mql = window.matchMedia(query);
      mql.addEventListener("change", onChange);
      return () => mql.removeEventListener("change", onChange);
    },
    [query],
  );
  return useSyncExternalStore(subscribe, () => window.matchMedia(query).matches);
}

/** Window narrower than 1000 px: sidebar becomes the 64 px rail, status bar hides (DESIGN §4). */
const RAIL_QUERY = "(max-width: 999px)";
export const useRailLayout = () => useMediaQuery(RAIL_QUERY);
