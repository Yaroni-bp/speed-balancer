import { AddDownloadHost } from "@/features/add-download/AddDownloadHost";
import { Alerts } from "./Alerts";
import { BootGate } from "./BootGate";
import { Nav } from "./Nav";
import { PreviewBanner } from "./PreviewBanner";
import { RoutePage } from "./pages";
import { useRoute } from "./router";
import { StatusBar } from "./StatusBar";
import { TitleBar } from "./TitleBar";

/** Window layout: title bar · (sidebar 216 px | rail 64 px below 1000 px) + page · status bar (≥ 1000 px). */
export function Shell() {
  const route = useRoute();
  return (
    <div className="flex h-full flex-col bg-canvas text-text">
      <TitleBar />
      <PreviewBanner />
      <div className="grid min-h-0 flex-1 grid-cols-[216px_minmax(0,1fr)] max-[999px]:grid-cols-[64px_minmax(0,1fr)]">
        <Nav />
        <main className="min-w-0 overflow-y-auto">
          <BootGate>
            <RoutePage key={route} route={route} />
          </BootGate>
        </main>
      </div>
      <StatusBar />
      <Alerts />
      <AddDownloadHost />
    </div>
  );
}
