import { useSyncExternalStore } from "react";

// Hash routes (#/downloads): no server fallback needed under Tauri's custom protocol or the Vite preview.
const ROUTES = ["overview", "downloads", "channels", "statistics", "settings"] as const;
export type Route = (typeof ROUTES)[number];
const DEFAULT_ROUTE: Route = "overview";

function isRoute(value: string): value is Route {
  return (ROUTES as readonly string[]).includes(value);
}

function currentRoute(): Route {
  const id = window.location.hash.replace(/^#\/?/, "");
  return isRoute(id) ? id : DEFAULT_ROUTE;
}

function subscribe(onChange: () => void): () => void {
  window.addEventListener("hashchange", onChange);
  return () => window.removeEventListener("hashchange", onChange);
}

export function useRoute(): Route {
  return useSyncExternalStore(subscribe, currentRoute);
}

export const routeHref = (route: Route): string => `#/${route}`;

export function navigate(route: Route): void {
  window.location.hash = `/${route}`;
}
