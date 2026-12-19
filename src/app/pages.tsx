import { type ComponentType, type LazyExoticComponent, lazy, Suspense } from "react";
import { Page, PageHeader } from "@/shared/components/Page";
import { type MessageKey, useT } from "@/shared/i18n";
import { PageSkeleton } from "./PageSkeleton";
import type { Route } from "./router";

/*
 * Page slots. A feature plugs its page in by creating src/features/<feature>/page.tsx with a default-exported
 * component (rendered inside the shell's scroll area; wrap it in <Page>). No edit of src/app is needed.
 */
const FEATURE_OF: Record<Route, string> = {
  overview: "dashboard",
  downloads: "downloads",
  channels: "channels",
  statistics: "statistics",
  settings: "settings",
};

const TITLE_OF: Record<Route, MessageKey> = {
  overview: "overview.title",
  downloads: "downloads.title",
  channels: "channels.title",
  statistics: "nav.stats",
  settings: "settings.title",
};

type PageModule = { default: ComponentType };
const FEATURE_PAGES = import.meta.glob<PageModule>("../features/*/page.tsx");
const lazyPages = new Map<Route, LazyExoticComponent<ComponentType> | null>();

function featurePage(route: Route): LazyExoticComponent<ComponentType> | null {
  if (!lazyPages.has(route)) {
    const load = FEATURE_PAGES[`../features/${FEATURE_OF[route]}/page.tsx`];
    lazyPages.set(route, load ? lazy(load) : null);
  }
  return lazyPages.get(route) ?? null;
}

/** Until a feature task lands, its slot shows only the page title. */
function EmptySlot({ route }: { route: Route }) {
  const { t } = useT();
  return (
    <Page>
      <PageHeader title={t(TITLE_OF[route])} />
    </Page>
  );
}

export function RoutePage({ route }: { route: Route }) {
  const Feature = featurePage(route);
  if (!Feature) return <EmptySlot route={route} />;
  return (
    <Suspense fallback={<PageSkeleton />}>
      <Feature />
    </Suspense>
  );
}
