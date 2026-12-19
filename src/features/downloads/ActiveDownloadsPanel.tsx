import type { DownloadSummary } from "@contracts";
import { useMemo } from "react";
import { routeHref } from "@/app/router";
import { DetailsHost } from "@/features/download-details/DetailsDrawer";
import { openDetails } from "@/features/download-details/store";
import { useT } from "@/shared/i18n";
import { useDownloads } from "@/shared/store";
import { Panel, PanelLink } from "@/shared/ui/panel";
import { DownloadRow } from "./DownloadRow";
import { countActive, countsAsActive } from "./model";
import { RemoveDialog } from "./RemoveDialog";
import { useRowEnv } from "./use-download-actions";

// Огляд shows the top 3–4 active items (DESIGN §4 dashboard template); the rest is one click away.
const OVERVIEW_ROWS = 4;

// "Активні" counts the same states as the status bar right below (T002 overview frame).
const isActive = (d: DownloadSummary) => countsAsActive(d.state);
const isShown = (d: DownloadSummary) => isActive(d) || d.state === "error";

/** Огляд block: newest downloading and failed items, with the same rows as the list page. */
export function ActiveDownloadsPanel() {
  const { t } = useT();
  const downloads = useDownloads();
  const meta = useMemo(
    () => ({
      active: countActive(downloads),
      errors: downloads.filter((d) => d.state === "error").length,
    }),
    [downloads],
  );
  const top = useMemo(() => downloads.filter(isShown).slice(0, OVERVIEW_ROWS), [downloads]);
  const { env, remove } = useRowEnv();

  // The dialog stays mounted even if its item leaves the top list (e.g. it just finished).
  return (
    <>
      {top.length > 0 ? (
        <Panel
          title={t("downloads.title")}
          meta={t("downloads.meta", meta)}
          end={<PanelLink href={routeHref("downloads")}>{t("downloads.all")}</PanelLink>}
        >
          <ul className="m-0 list-none p-0">
            {top.map((d) => (
              <li
                key={d.id}
                // biome-ignore lint/a11y/noNoninteractiveTabindex: a focusable row; Enter opens its details (as on the list page).
                tabIndex={0}
                onKeyDown={(e) => {
                  if (e.key === "Enter" && e.target === e.currentTarget) openDetails(d.id, e.currentTarget);
                }}
                className="overflow-hidden border-line border-t outline-offset-[-2px] last:rounded-b-lg"
              >
                <DownloadRow d={d} env={env} />
              </li>
            ))}
          </ul>
        </Panel>
      ) : null}
      <RemoveDialog request={remove.request} onClose={remove.close} />
      <DetailsHost />
    </>
  );
}
