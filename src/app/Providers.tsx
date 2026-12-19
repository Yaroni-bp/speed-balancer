import { type ReactNode, useEffect } from "react";
import { useLanguage } from "@/shared/i18n";
import { useSettings } from "@/shared/store";
import { startSync } from "@/shared/store/sync";
import { TooltipProvider } from "@/shared/ui/tooltip";

/** Mirrors settings onto <html>: data-theme (dark by default) and lang. */
function useDocumentSettings(): void {
  const theme = useSettings()?.theme ?? "dark";
  const lang = useLanguage();
  useEffect(() => {
    document.documentElement.dataset.theme = theme;
  }, [theme]);
  useEffect(() => {
    document.documentElement.lang = lang;
  }, [lang]);
}

export function Providers({ children }: { children: ReactNode }) {
  useEffect(() => startSync(), []);
  useDocumentSettings();
  return <TooltipProvider>{children}</TooltipProvider>;
}
