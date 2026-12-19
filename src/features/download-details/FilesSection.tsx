import type { DownloadFocusLive, DownloadSummary, TorrentFileDetail } from "@contracts";
import { Check } from "lucide-react";
import { useMemo } from "react";
import { useWindowedList } from "@/features/downloads/use-windowed-list";
import { useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { formatBytes } from "@/shared/lib/format";
import { ICON } from "@/shared/ui/icon";
import { filePercent, filesSummary } from "./model";
import { Section } from "./parts";

// Fixed row height: the windowed list renders only the rows near the drawer body's viewport (10 000+ files).
const FILE_ROW_PX = 36;
const NO_PIN = -1;

const baseName = (path: string) => path.slice(path.lastIndexOf("/") + 1);

interface FileRowProps {
  d: DownloadSummary;
  file: TorrentFileDetail;
  position: number;
  focus: DownloadFocusLive | null;
}

function FileProgress({ d, file, position, focus }: FileRowProps) {
  const { t } = useT();
  if (!file.selected) return <span className="text-[12.5px] text-text-2">{t("drawer.file.skipped")}</span>;
  const p = filePercent(d, file, position, focus);
  if (p === null) return null;
  return (
    <span className="flex items-center gap-2">
      <span aria-hidden className="h-1 flex-1 overflow-hidden rounded-[2px] bg-track">
        <i
          className="block h-full bg-text-2 transition-[width] duration-300 ease-out"
          style={{ width: `${p}%` }}
        />
      </span>
      <span className="tabular w-11 text-right text-[12.5px] text-text-2">{t("dl.percent", { p })}</span>
    </span>
  );
}

/** One file: selection mark (read-only here), name, size, progress or "Не завантажується". */
function FileRow(props: FileRowProps) {
  const { lang } = useT();
  const { file } = props;
  return (
    <>
      <span className="grid size-[18px] place-items-center text-text-2">
        {file.selected ? <Check {...ICON} className="size-3.5" /> : null}
      </span>
      <span title={file.path} className={cn("min-w-0 truncate text-[13px]", !file.selected && "text-text-2")}>
        {baseName(file.path)}
      </span>
      <span className="tabular text-[12.5px] text-text-2">{formatBytes(file.sizeBytes, lang)}</span>
      <FileProgress {...props} />
    </>
  );
}

interface FilesProps {
  d: DownloadSummary;
  files: readonly TorrentFileDetail[];
  focus: DownloadFocusLive | null;
}

/** Torrent Файли with the selection summary; the list is windowed inside the drawer's scroll body. */
export function FilesSection({ d, files, focus }: FilesProps) {
  const tr = useT();
  const keys = useMemo(() => files.map((f) => String(f.index)), [files]);
  const summary = useMemo(() => filesSummary(files, tr), [files, tr]);
  const win = useWindowedList({ keys, estimate: FILE_ROW_PX, pinned: NO_PIN });
  return (
    <Section
      title={tr.t("drawer.files")}
      extra={<span className="tabular font-normal text-[12.5px] text-text-2">{summary}</span>}
    >
      <ul
        ref={win.listRef}
        aria-label={tr.t("drawer.files")}
        className="relative m-0 list-none p-0"
        style={{ height: win.total }}
      >
        {win.rows.map(({ index, top }) => (
          <li
            key={keys[index]}
            aria-posinset={index + 1}
            aria-setsize={files.length}
            style={{ top, height: FILE_ROW_PX }}
            className="absolute inset-x-0 grid grid-cols-[18px_minmax(0,1fr)_auto_118px] items-center gap-2.5 border-line border-t"
          >
            <FileRow d={d} file={files[index]} position={index} focus={focus} />
          </li>
        ))}
      </ul>
    </Section>
  );
}
