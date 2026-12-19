import type { ExcludedApp } from "@contracts";
import { Check, LoaderCircle, Network, Plus, RotateCw } from "lucide-react";
import { useT } from "@/shared/i18n";
import { Banner } from "@/shared/ui/banner";
import { Button } from "@/shared/ui/button";
import { EmptyState } from "@/shared/ui/empty-state";
import { ICON } from "@/shared/ui/icon";
import { AppList, ExclusionRow, SkeletonRows } from "./ExclusionRow";
import { useAppsWithConnections } from "./use-apps-with-connections";
import { pathKey } from "./use-exclusions";

function Loading() {
  const { t } = useT();
  return (
    <>
      <p role="status" className="m-0 flex items-center gap-2 text-sm text-text-2">
        <LoaderCircle {...ICON} className="spin size-4" />
        {t("excl.add.loading")}
      </p>
      <AppList label={t("excl.add")} busy>
        <SkeletonRows />
      </AppList>
    </>
  );
}

interface PickListProps {
  apps: ExcludedApp[];
  excludedKeys: ReadonlySet<string>;
  pending: boolean;
  onAdd: (path: string) => void;
}

/** Apps stay in place after an add and flip to "Уже у винятках", so the list never jumps under the pointer. */
function PickList({ apps, excludedKeys, pending, onAdd }: PickListProps) {
  const { t } = useT();
  return (
    <AppList label={t("excl.add")}>
      {apps.map((app) => (
        <ExclusionRow key={app.path} app={app}>
          {excludedKeys.has(pathKey(app.path)) ? (
            <span className="inline-flex items-center gap-1 whitespace-nowrap text-sm text-text-2">
              <Check {...ICON} className="size-3.5 text-ok-text" />
              {t("excl.add.already")}
            </span>
          ) : (
            <Button
              size="sm"
              disabled={pending}
              aria-label={t("excl.add.item.aria", { name: app.name })}
              onClick={() => onAdd(app.path)}
            >
              <Plus aria-hidden strokeWidth={1.6} />
              {t("excl.add.item")}
            </Button>
          )}
        </ExclusionRow>
      ))}
    </AppList>
  );
}

/** "Додати програму" view body: apps with connections now, with loading / empty / error + retry. */
export function AppPicker(props: Omit<PickListProps, "apps">) {
  const { t } = useT();
  const { state, reload } = useAppsWithConnections();
  const retry = (label: string) => (
    <Button size="sm" onClick={() => void reload()}>
      <RotateCw aria-hidden strokeWidth={1.6} />
      {label}
    </Button>
  );
  if (state.status === "loading") return <Loading />;
  if (state.status === "error") {
    return (
      <Banner tone="err" title={t("excl.add.error.title")} actions={retry(t("session.retry"))}>
        {t("excl.add.error.body")}
      </Banner>
    );
  }
  if (state.apps.length === 0) {
    return (
      <EmptyState icon={Network} title={t("excl.add.empty.title")} action={retry(t("excl.add.refresh"))}>
        {t("excl.add.empty.body")}
      </EmptyState>
    );
  }
  return <PickList apps={state.apps} {...props} />;
}
