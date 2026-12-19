import type { AppError, ExcludedApp } from "@contracts";
import { useCallback, useEffect, useRef, useState } from "react";
import { invoke, toAppError } from "@/shared/ipc";
import { useSaveCommand } from "@/shared/lib/use-save-command";

/** FR-064: the list holds at most this many apps; the server reason `limit` decides, the UI only pre-checks. */
export const MAX_EXCLUSIONS = 200;

type ListState =
  | { status: "loading" }
  | { status: "error"; error: AppError }
  | { status: "ready"; apps: ExcludedApp[] };

type Mutation = { cmd: "exclusion_add" | "exclusion_remove"; path: string };

/** Approximates the D31 identity (case and slash insensitive) for "already excluded" marks; the core decides. */
export const pathKey = (path: string): string => path.replaceAll("/", "\\").toLowerCase();

/** File name after the last separator; `{name}` of the duplicate reason when the core gives none. */
export const fileName = (path: string): string => path.split(/[\\/]/).pop() ?? path;

/**
 * The excluded-apps list: loaded once, replaced whole by every add/remove answer (nothing optimistic,
 * so a rejected add changes nothing). One mutation at a time; its error and path stay for the inline reason.
 */
export function useExclusions() {
  const [list, setList] = useState<ListState>({ status: "loading" });
  const [lastPath, setLastPath] = useState("");
  const loadId = useRef(0);

  const load = useCallback(async () => {
    const id = ++loadId.current;
    setList({ status: "loading" });
    try {
      const apps = await invoke("exclusions_list");
      if (id === loadId.current) setList({ status: "ready", apps });
    } catch (err) {
      if (id === loadId.current) setList({ status: "error", error: toAppError(err) });
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const mutation = useSaveCommand(async ({ cmd, path }: Mutation) => {
    const apps = await invoke(cmd, { path });
    loadId.current++;
    setList({ status: "ready", apps });
  });

  const run = (cmd: Mutation["cmd"], path: string) => {
    setLastPath(path);
    return mutation.save({ cmd, path });
  };

  return {
    list,
    reload: load,
    add: (path: string) => run("exclusion_add", path),
    remove: (path: string) => run("exclusion_remove", path),
    pending: mutation.pending,
    error: mutation.error,
    lastPath,
  };
}

export type Exclusions = ReturnType<typeof useExclusions>;
