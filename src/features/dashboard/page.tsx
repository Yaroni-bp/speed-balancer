import { AddButton } from "@/features/add-download/AddButton";
import { ChannelsPanel } from "@/features/channels/ChannelsPanel";
import { ActiveDownloadsPanel } from "@/features/downloads/ActiveDownloadsPanel";
import { SessionPanel } from "@/features/session/SessionPanel";
import { Page, PageHeader } from "@/shared/components/Page";
import { useT } from "@/shared/i18n";
import { FlowPanel } from "./FlowPanel";
import { NoticeBanners } from "./NoticeBanners";
import { OverviewSub } from "./OverviewSub";

/** Огляд (DESIGN §4 dashboard template): notices · header · session + merge diagram · channels. */
export default function OverviewPage() {
  const { t } = useT();
  return (
    <Page>
      <NoticeBanners />
      <PageHeader title={t("overview.title")} sub={<OverviewSub />} actions={<AddButton />} />
      <div className="grid grid-cols-[minmax(300px,340px)_minmax(0,1fr)] gap-4 max-[999px]:grid-cols-[minmax(272px,292px)_minmax(0,1fr)] max-[859px]:grid-cols-1">
        <SessionPanel />
        <FlowPanel />
      </div>
      <ChannelsPanel overview />
      <ActiveDownloadsPanel />
    </Page>
  );
}
