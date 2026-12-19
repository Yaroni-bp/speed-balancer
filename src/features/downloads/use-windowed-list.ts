import { type RefObject, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";

// Rows rendered beyond the visible area so fast scrolling doesn't flash empty space.
const OVERSCAN_PX = 480;

interface Viewport {
  /** Scroll position relative to the list's top edge (negative while the list starts below the fold). */
  top: number;
  height: number;
}

function scrollParent(el: HTMLElement): HTMLElement {
  for (let p = el.parentElement; p; p = p.parentElement) {
    const { overflowY } = getComputedStyle(p);
    if (overflowY === "auto" || overflowY === "scroll") return p;
  }
  return document.documentElement;
}

/** Tracks which part of the list the scroll container (the shell's <main>) shows; rAF-throttled. */
function useViewport(listRef: RefObject<HTMLElement | null>): Viewport {
  const [view, setView] = useState<Viewport>({ top: 0, height: 0 });
  useLayoutEffect(() => {
    const list = listRef.current;
    if (!list) return;
    const parent = scrollParent(list);
    let frame = 0;
    const update = () => {
      frame = 0;
      const top = parent.getBoundingClientRect().top - list.getBoundingClientRect().top;
      const height = parent.clientHeight;
      setView((v) => (v.top === top && v.height === height ? v : { top, height }));
    };
    const schedule = () => {
      if (!frame) frame = requestAnimationFrame(update);
    };
    update();
    parent.addEventListener("scroll", schedule, { passive: true });
    const resize = new ResizeObserver(schedule);
    resize.observe(parent);
    resize.observe(list);
    return () => {
      parent.removeEventListener("scroll", schedule);
      resize.disconnect();
      cancelAnimationFrame(frame);
    };
  }, [listRef]);
  return view;
}

/** Measured row heights by key (rows wrap, carry notices or not); `version` bumps when one changes. */
function useRowHeights() {
  const heights = useRef(new Map<string, number>());
  const [version, setVersion] = useState(0);
  const observer = useMemo(
    () =>
      new ResizeObserver((entries) => {
        let changed = false;
        for (const entry of entries) {
          const el = entry.target as HTMLElement;
          const key = el.dataset.key;
          if (key && heights.current.get(key) !== el.offsetHeight) {
            heights.current.set(key, el.offsetHeight);
            changed = true;
          }
        }
        if (changed) setVersion((v) => v + 1);
      }),
    [],
  );
  useEffect(() => () => observer.disconnect(), [observer]);
  const measure = useCallback(
    (el: HTMLElement | null) => {
      if (!el) return;
      observer.observe(el);
      return () => observer.unobserve(el);
    },
    [observer],
  );
  return { heights: heights.current, version, measure };
}

/** Index of the row that contains `y` (offsets = prefix sums, length n + 1). */
function rowAt(offsets: number[], y: number): number {
  let lo = 0;
  let hi = offsets.length - 2;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (offsets[mid + 1] <= y) lo = mid + 1;
    else hi = mid;
  }
  return Math.max(0, lo);
}

interface WindowedRow {
  index: number;
  top: number;
}

interface Options {
  keys: readonly string[];
  /** Height used until a row has been measured. */
  estimate: number;
  /** Always rendered (the focused row), so focus never lands on an unmounted element. */
  pinned: number;
}

/** Windowed rows inside the page scroller: only rows near the viewport are in the DOM (no dependency). */
export function useWindowedList({ keys, estimate, pinned }: Options) {
  const listRef = useRef<HTMLUListElement>(null);
  const view = useViewport(listRef);
  const { heights, version, measure } = useRowHeights();

  // biome-ignore lint/correctness/useExhaustiveDependencies: `version` signals new measurements in the heights map.
  const offsets = useMemo(() => {
    const out = [0];
    for (const key of keys) out.push(out[out.length - 1] + (heights.get(key) ?? estimate));
    return out;
  }, [keys, heights, estimate, version]);

  const rows = useMemo(() => {
    if (keys.length === 0) return [];
    const start = rowAt(offsets, view.top - OVERSCAN_PX);
    const end = Math.min(keys.length - 1, rowAt(offsets, view.top + view.height + OVERSCAN_PX));
    const indexes = new Set<number>();
    for (let i = start; i <= end; i++) indexes.add(i);
    if (pinned >= 0 && pinned < keys.length) indexes.add(pinned);
    return [...indexes].sort((a, b) => a - b).map((index): WindowedRow => ({ index, top: offsets[index] }));
  }, [keys.length, offsets, view, pinned]);

  const scrollToIndex = useCallback(
    (index: number) => {
      const list = listRef.current;
      if (!list) return;
      const parent = scrollParent(list);
      const listTop =
        list.getBoundingClientRect().top - parent.getBoundingClientRect().top + parent.scrollTop;
      const top = listTop + offsets[index];
      const bottom = listTop + offsets[index + 1];
      if (top < parent.scrollTop) parent.scrollTop = top;
      else if (bottom > parent.scrollTop + parent.clientHeight)
        parent.scrollTop = bottom - parent.clientHeight;
    },
    [offsets],
  );

  return { listRef, total: offsets[offsets.length - 1], rows, measure, scrollToIndex };
}
