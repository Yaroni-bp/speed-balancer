import { Page, PageHeader } from "@/shared/components/Page";
import { useT } from "@/shared/i18n";
import { ChannelsPanel, useSelectedMeta } from "./ChannelsPanel";

/** Канали: the full channel table (DESIGN §4 list-page template); the count leads the sub, the panel has no title. */
export default function ChannelsPage() {
  const { t } = useT();
  const meta = useSelectedMeta();
  const sub = (
    <>
      <span className="tabular">{meta}</span>
      <span aria-hidden className="mx-1.5 text-text-3">
        ·
      </span>
      {t("channels.sub")}
    </>
  );
  return (
    <Page>
      <PageHeader title={t("channels.title")} sub={sub} />
      <ChannelsPanel />
    </Page>
  );
}
