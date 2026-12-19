import type { TorrentFileEntry } from "@contracts";
import { useEffect, useId, useRef, useState } from "react";
import { useT } from "@/shared/i18n";
import { formatBytes } from "@/shared/lib/format";
import { Checkbox } from "@/shared/ui/checkbox";

// Rows are a fixed 36 px; the list scrolls after 6 rows and renders only the rows near the view (1 000+ files).
const ROW_PX = 36;
const VIEW_PX = 216;
const OVERSCAN_ROWS = 8;

interface FileSelection {
  selected: ReadonlySet<number>;
  toggle: (index: number) => void;
  setAll: (on: boolean) => void;
}

/** All files checked at first; header box sets all / none. */
export function useFileSelection(files: readonly TorrentFileEntry[]): FileSelection {
  const [selected, setSelected] = useState<ReadonlySet<number>>(() => new Set(files.map((f) => f.index)));
  const toggle = (index: number) =>
    setSelected((prev) => {
      const next = new Set(prev);
      if (!next.delete(index)) next.add(index);
      return next;
    });
  const setAll = (on: boolean) => setSelected(new Set(on ? files.map((f) => f.index) : []));
  return { selected, toggle, setAll };
}

function FileRow({ file, on, onToggle }: { file: TorrentFileEntry; on: boolean; onToggle: () => void }) {
  const { t, lang } = useT();
  const slash = file.path.lastIndexOf("/");
  return (
    <li className="grid h-9 grid-cols-[18px_minmax(0,1fr)_auto] items-center gap-2.5 border-line border-t px-3 first:border-t-0 hover:bg-row-hover">
      <Checkbox
        checked={on}
        onChange={onToggle}
        aria-label={t("add.torrent.file.toggle", { path: file.path })}
      />
      <span title={file.path} className="truncate text-[13px]">
        {slash >= 0 ? <span className="text-text-2">{file.path.slice(0, slash + 1)}</span> : null}
        {file.path.slice(slash + 1)}
      </span>
      <span className="tabular text-sm text-text-2">{formatBytes(file.sizeBytes, lang)}</span>
    </li>
  );
}

function AllBox({ files, selection }: { files: readonly TorrentFileEntry[]; selection: FileSelection }) {
  const { t, lang } = useT();
  const id = useId();
  const box = useRef<HTMLInputElement>(null);
  const count = selection.selected.size;
  const mixed = count > 0 && count < files.length;
  useEffect(() => {
    if (box.current) box.current.indeterminate = mixed;
  }, [mixed]);
  const size = files.reduce((sum, f) => (selection.selected.has(f.index) ? sum + f.sizeBytes : sum), 0);
  return (
    <div className="flex items-center gap-2.5 border-line border-b bg-hover px-3 py-2">
      <label htmlFor={id} className="inline-flex cursor-pointer items-center gap-2.5 text-[13.5px]">
        <Checkbox
          ref={box}
          id={id}
          checked={count === files.length}
          onChange={(e) => selection.setAll(e.target.checked)}
        />
        {t("add.torrent.files.all")}
      </label>
      <span className="flex-1" />
      <span className="tabular text-sm text-text-2">
        {t("add.torrent.files.summary", {
          selected: count,
          total: files.length,
          size: formatBytes(size, lang),
        })}
      </span>
    </div>
  );
}

/** Torrent file list (T003): tri-state "all" row, per-file checkboxes, sizes right, windowed rows. */
export function FileList({
  files,
  selection,
}: {
  files: readonly TorrentFileEntry[];
  selection: FileSelection;
}) {
  const [scrollTop, setScrollTop] = useState(0);
  const start = Math.max(0, Math.floor(scrollTop / ROW_PX) - OVERSCAN_ROWS);
  const end = Math.min(files.length, Math.ceil((scrollTop + VIEW_PX) / ROW_PX) + OVERSCAN_ROWS);
  return (
    <div className="overflow-hidden rounded-md border border-line-strong">
      <AllBox files={files} selection={selection} />
      <ul
        onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)}
        style={{
          maxHeight: VIEW_PX,
          paddingTop: start * ROW_PX,
          paddingBottom: (files.length - end) * ROW_PX,
        }}
        className="m-0 list-none overflow-auto overscroll-contain pl-0"
      >
        {files.slice(start, end).map((f) => (
          <FileRow
            key={f.index}
            file={f}
            on={selection.selected.has(f.index)}
            onToggle={() => selection.toggle(f.index)}
          />
        ))}
      </ul>
    </div>
  );
}
