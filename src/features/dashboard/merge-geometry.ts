/** One diagram row: a channel label on the left, its curve into the total on the right. */
export interface FlowRow {
  id: string;
  name: string;
  colour: string;
  selected: boolean;
  bps: number;
  share: number;
}

interface FlowCurve {
  id: string;
  d: string;
  /** Data colour for carrying channels, muted dashed otherwise. */
  stroke: string | null;
  width: number;
}

export const ROW_HEIGHT = 68;
// DESIGN §1 signature: stroke width = share; whole bundle 20 px at 100 %, min 2 px when traffic > 0.
const MAX_STROKE = 20;
const MIN_STROKE = 2;
const DASHED_STROKE = 1.5;
const VIEW_W = 100;
const STUB_END = 34;
const CTRL_1 = 55;
const CTRL_2 = 45;

const curve = (y0: number, y1: number) => `M0 ${y0} C${CTRL_1} ${y0} ${CTRL_2} ${y1} ${VIEW_W} ${y1}`;

/** SVG paths in a viewBox of 100 × rows·68 (y in px): carrying lines stack around the centre, by share. */
export function mergeCurves(rows: FlowRow[]): FlowCurve[] {
  const centre = (rows.length * ROW_HEIGHT) / 2;
  const carrying = rows.filter((r) => r.selected && r.bps > 0);
  const widths = new Map(carrying.map((r) => [r.id, Math.max(MIN_STROKE, r.share * MAX_STROKE)]));
  let top = centre - [...widths.values()].reduce((sum, w) => sum + w, 0) / 2;
  const ends = new Map<string, number>();
  for (const r of carrying) {
    const w = widths.get(r.id) ?? MIN_STROKE;
    ends.set(r.id, top + w / 2);
    top += w;
  }
  return rows.map((r, i) => {
    const y0 = i * ROW_HEIGHT + ROW_HEIGHT / 2;
    const end = ends.get(r.id);
    if (!r.selected)
      return { id: r.id, d: `M0 ${y0} L${STUB_END} ${y0}`, stroke: null, width: DASHED_STROKE };
    if (end === undefined) return { id: r.id, d: curve(y0, centre), stroke: null, width: DASHED_STROKE };
    return { id: r.id, d: curve(y0, end), stroke: r.colour, width: widths.get(r.id) ?? MIN_STROKE };
  });
}
