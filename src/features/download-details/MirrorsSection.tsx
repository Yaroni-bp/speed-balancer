import type { MirrorSkipReason, MirrorStatus } from "@contracts";
import { type MessageKey, useT } from "@/shared/i18n";
import { Section } from "./parts";

const SKIP_KEYS: Record<MirrorSkipReason, MessageKey> = {
  off: "drawer.mirrors.off",
  singleStream: "drawer.mirrors.singleStream",
  noRanges: "drawer.mirrors.noRanges",
  sizeMismatch: "drawer.mirrors.sizeMismatch",
  changed: "drawer.mirrors.changed",
  unreachable: "drawer.mirrors.unreachable",
  failed: "drawer.mirrors.failed",
};

/** Дзеркала (FR-077): each mirror's host and what happened to it, live through `download:changed`. */
export function MirrorsSection({ mirrors }: { mirrors: readonly MirrorStatus[] }) {
  const { t } = useT();
  if (mirrors.length === 0) return null;
  return (
    <Section title={t("drawer.mirrors")}>
      <ul className="m-0 list-none p-0">
        {mirrors.map(({ host, skip }, i) => (
          // biome-ignore lint/suspicious/noArrayIndexKey: the order never changes and two mirrors may share a host.
          <li key={i} className="border-line border-t py-2 text-[13px] first:border-t-0 first:pt-0">
            <span title={host} className="block truncate">
              {host}
            </span>
            <span className="block text-[12.5px] text-text-2">
              {t(skip === null ? "drawer.mirrors.inUse" : SKIP_KEYS[skip])}
            </span>
          </li>
        ))}
      </ul>
    </Section>
  );
}
