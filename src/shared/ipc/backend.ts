import type { CommandName, EventName, Events } from "@contracts";
import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen as tauriListen } from "@tauri-apps/api/event";

export type Unlisten = () => void;

/** The two transports behind invoke/listen: the Tauri core, or the dev-only fixture preview. */
export interface Backend {
  preview: boolean;
  invoke(cmd: CommandName, req: unknown): Promise<unknown>;
  listen<E extends EventName>(event: E, cb: (payload: Events[E]) => void): Promise<Unlisten>;
}

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

const tauriBackend: Backend = {
  preview: false,
  invoke: (cmd, req) => (req === undefined ? tauriInvoke(cmd) : tauriInvoke(cmd, { req })),
  listen: (event, cb) => tauriListen(event, (e) => cb(e.payload as Events[typeof event])),
};

let backend: Promise<Backend> | null = null;

async function load(): Promise<Backend> {
  if (isTauri()) return tauriBackend;
  // Dead branch in release builds: preview.ts and the fixtures never reach dist/.
  if (import.meta.env.DEV) return (await import("./preview")).previewBackend;
  return tauriBackend;
}

export function getBackend(): Promise<Backend> {
  backend ??= load();
  return backend;
}
