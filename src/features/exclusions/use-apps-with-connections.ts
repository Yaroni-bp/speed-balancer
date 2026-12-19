import type { ExcludedApp } from "@contracts";
import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@/shared/ipc";

type PickerState = { status: "loading" } | { status: "error" } | { status: "ready"; apps: ExcludedApp[] };

/** "Add app" list, fetched fresh each time the view opens; answers that arrive after leaving it are dropped. */
export function useAppsWithConnections() {
  const [state, setState] = useState<PickerState>({ status: "loading" });
  const requestId = useRef(0);

  const load = useCallback(async () => {
    const id = ++requestId.current;
    setState({ status: "loading" });
    try {
      const apps = await invoke("apps_with_connections");
      if (id === requestId.current) setState({ status: "ready", apps });
    } catch {
      if (id === requestId.current) setState({ status: "error" });
    }
  }, []);

  useEffect(() => {
    void load();
    return () => {
      requestId.current++;
    };
  }, [load]);

  return { state, reload: load };
}
