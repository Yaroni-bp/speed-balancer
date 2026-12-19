import type { AppError, ExtensionFolderReq } from "@contracts";
import { useState } from "react";
import { invoke, toAppError } from "@/shared/ipc";

export type ExtensionBuild = ExtensionFolderReq["browser"];

interface Failure {
  browser: ExtensionBuild;
  error: AppError;
}

/**
 * `extension_open_folder` for one build (Chromium by default): one call at a time. The error is shown next to
 * the button (a toast behind the how-to modal would be hidden from screen readers); the button itself is the retry.
 * An error belongs to the build it came from, so switching the How-to segment doesn't show a stale one.
 */
export function useOpenExtensionFolder(browser: ExtensionBuild = "chromium") {
  const [opening, setOpening] = useState(false);
  const [failure, setFailure] = useState<Failure | null>(null);
  const open = async () => {
    if (opening) return;
    setOpening(true);
    setFailure(null);
    try {
      await invoke("extension_open_folder", { browser });
    } catch (err) {
      setFailure({ browser, error: toAppError(err) });
    } finally {
      setOpening(false);
    }
  };
  const error = failure?.browser === browser ? failure.error : null;
  return { opening, error, open: () => void open() };
}
