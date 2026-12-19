import { PageSkeleton } from "@/app/PageSkeleton";
import { Page, PageHeader } from "@/shared/components/Page";
import { type MessageKey, useT } from "@/shared/i18n";
import { useBoot, useSettings } from "@/shared/store";
import { DownloadsSection } from "./DownloadsSection";
import { GeneralSection } from "./GeneralSection";
import { IntegrationsSection } from "./IntegrationsSection";
import { NetworkSection } from "./NetworkSection";
import { SettingsSection } from "./SettingRow";
import { TorrentsSection } from "./TorrentsSection";

const SECTIONS: { id: string; label: MessageKey }[] = [
  { id: "settings-general", label: "settings.nav.general" },
  { id: "settings-downloads", label: "settings.nav.downloads" },
  { id: "settings-torrents", label: "settings.nav.torrents" },
  { id: "settings-network", label: "settings.nav.network" },
  { id: "settings-integrations", label: "settings.nav.integrations" },
  { id: "settings-about", label: "settings.nav.about" },
];

/** Left sub-nav of jump links (168 px), hidden below 1000 px where the sections simply stack. */
function SectionNav() {
  const { t } = useT();
  // Hash routing owns location.hash, so the links scroll in place instead of navigating.
  const jump = (id: string) => document.getElementById(id)?.scrollIntoView({ block: "start" });
  return (
    <nav aria-label={t("settings.nav.aria")} className="sticky top-0 w-[168px] shrink-0 max-[999px]:hidden">
      <ul className="m-0 flex list-none flex-col gap-0.5 p-0">
        {SECTIONS.map(({ id, label }) => (
          <li key={id}>
            <button
              type="button"
              onClick={() => jump(id)}
              className="flex h-8 w-full items-center rounded-sm px-2.5 text-left font-medium text-[13px] text-text-2 hover:bg-hover hover:text-text"
            >
              {t(label)}
            </button>
          </li>
        ))}
      </ul>
    </nav>
  );
}

function AboutSection() {
  const { t } = useT();
  const { version } = useBoot();
  return (
    <SettingsSection id="settings-about" title={t("settings.nav.about")}>
      <div className="flex flex-col gap-1 px-4 py-3 text-sm text-text-2">
        <p className="m-0 font-medium text-base text-text">
          {t("app.name")}
          {version ? ` · ${t("app.version", { v: version })}` : null}
        </p>
        <p className="m-0">{t("settings.about.body")}</p>
        <p className="m-0">{t("settings.about.data")}</p>
      </div>
    </SettingsSection>
  );
}

export default function SettingsPage() {
  const { t } = useT();
  const settings = useSettings();
  if (!settings) return <PageSkeleton />;
  return (
    <Page>
      <PageHeader title={t("settings.title")} sub={t("settings.sub")} />
      <div className="flex items-start gap-7">
        <SectionNav />
        <div className="flex w-full min-w-0 max-w-[720px] flex-col gap-4">
          <GeneralSection settings={settings} />
          <DownloadsSection settings={settings} />
          <TorrentsSection settings={settings} />
          <NetworkSection />
          <IntegrationsSection />
          <AboutSection />
        </div>
      </div>
    </Page>
  );
}
