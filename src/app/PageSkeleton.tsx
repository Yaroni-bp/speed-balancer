import { Page } from "@/shared/components/Page";
import { useT } from "@/shared/i18n";

const ROWS = [0, 1, 2];

function SkeletonRow() {
  return (
    <div className="flex h-[52px] items-center gap-3 border-line border-t px-4">
      <span className="skeleton size-[30px] shrink-0 rounded-sm" />
      <span className="flex min-w-0 flex-1 flex-col gap-2">
        <span className="skeleton h-3 w-2/3" />
        <span className="skeleton h-2.5 w-1/3" />
      </span>
      <span className="skeleton h-3 w-16" />
    </div>
  );
}

/** Loading layout matching the final page (header, panel, rows); no shimmer. */
export function PageSkeleton() {
  const { t } = useT();
  return (
    <Page>
      <div role="status" aria-busy="true" aria-label={t("shell.loading")} className="flex flex-col gap-4">
        <div className="flex flex-col gap-2">
          <span className="skeleton h-[22px] w-40" />
          <span className="skeleton h-3 w-72 max-w-full" />
        </div>
        <div className="rounded-lg border border-line bg-surface">
          <div className="px-4 pt-3.5 pb-2.5">
            <span className="skeleton block h-3.5 w-28" />
          </div>
          {ROWS.map((row) => (
            <SkeletonRow key={row} />
          ))}
        </div>
      </div>
    </Page>
  );
}
