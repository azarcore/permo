// The mini-map's geometry: the plan sheets drawn isometric, one slab per
// level, pulled apart, the highest level at the top. Pure functions; model
// coordinates are metres, drawing units are SVG user units.

import type { SpaceView } from "../api/queries";
import { parentIds, partsBounds, planSheets, type PlanPart } from "./plan";

export interface IsoLevel {
  level: SpaceView;
  /** The level's offset down the drawing: model (minX, minY) of the site lands at this y. */
  y: number;
  /** The range drawn against this level (its rooms included): what a volume must overlap to be on it. */
  zMin: number;
  zMax: number;
  /** The level's slab: its outline's bounding box, as SVG polygon points. */
  slab: string;
  /** Its rooms (not containers), one entry per drawn part. */
  rooms: { space: SpaceView; points: string }[];
}

export interface IsoDrawing {
  /** Highest level first. */
  levels: IsoLevel[];
  viewBox: string;
  /** Some plan parts on `level`, as SVG polygon points (one string per part). */
  toPoints(parts: readonly PlanPart[], level: IsoLevel): string[];
}

const DEFAULT_WIDTH = 320;
const PAD = 4;
/** How thick a slab is drawn (its edge, below its top). */
export const SLAB_THICKNESS = 4;
const CIRCLE_SIDES = 16;

/** A plan part's outline as model (x, y) points. */
function outline(part: PlanPart): [number, number][] {
  if (part.kind === "rect") {
    const { x, y, w, h } = part;
    return [
      [x, y],
      [x + w, y],
      [x + w, y + h],
      [x, y + h],
    ];
  }
  if (part.kind === "poly") return part.points;
  return Array.from({ length: CIRCLE_SIDES }, (_, i) => {
    const a = (2 * Math.PI * i) / CIRCLE_SIDES;
    return [part.cx + part.r * Math.cos(a), part.cy + part.r * Math.sin(a)] as [number, number];
  });
}

const round = (n: number) => Math.round(n * 1000) / 1000;

/**
 * The levels of `spaces` drawn isometric (x' = (x - y)·k, y' = (x + y)·k/2 +
 * offset, relative to the site's corner), `width` units wide. Spaces on no
 * level are not drawn.
 */
export function isoLevels(spaces: readonly SpaceView[], opts: { width?: number } = {}): IsoDrawing {
  const width = opts.width ?? DEFAULT_WIDTH;
  const parents = parentIds(spaces);
  const sheets = planSheets(spaces).filter((s) => s.level !== null);

  // One footprint for every level, so the slabs line up.
  let [x0, y0, x1, y1] = [Infinity, Infinity, -Infinity, -Infinity];
  for (const s of sheets) {
    const own = partsBounds(s.outline);
    const b = Number.isFinite(own[0]) ? own : partsBounds(s.rooms.flatMap((r) => r.parts));
    if (!Number.isFinite(b[0])) continue;
    [x0, y0, x1, y1] = [Math.min(x0, b[0]), Math.min(y0, b[1]), Math.max(x1, b[2]), Math.max(y1, b[3])];
  }
  if (!Number.isFinite(x0)) [x0, y0, x1, y1] = [0, 0, 10, 10];
  const span = Math.max(1e-6, x1 - x0 + (y1 - y0));
  const k = (width - 2 * PAD) / span;
  const depth = (span * k) / 2; // one slab's height on the drawing
  const n = sheets.length;
  // Pulled apart: each level starts below the one above it (slab edge and
  // a margin included), so no slab covers the rooms of the level below.
  const gap = n > 1 ? depth + SLAB_THICKNESS + Math.max(4, depth * 0.08) : 0;

  const project = (pts: readonly [number, number][], offset: number) =>
    pts
      .map(([x, y]) => {
        const dx = x - x0;
        const dy = y - y0;
        return `${round((dx - dy) * k)},${round(((dx + dy) * k) / 2 + offset)}`;
      })
      .join(" ");

  const levels: IsoLevel[] = sheets.map((s, i) => {
    const y = i * gap;
    const own = partsBounds(s.outline);
    const [sx0, sy0, sx1, sy1] = Number.isFinite(own[0]) ? own : [x0, y0, x1, y1];
    return {
      level: s.level as SpaceView,
      y,
      zMin: s.drawMin,
      zMax: s.drawMax,
      slab: project(
        [
          [sx0, sy0],
          [sx1, sy0],
          [sx1, sy1],
          [sx0, sy1],
        ],
        y,
      ),
      rooms: s.rooms
        .filter((r) => !parents.has(r.space.id))
        .flatMap((r) => r.parts.map((p) => ({ space: r.space, points: project(outline(p), y) }))),
    };
  });

  const height = depth + (n > 1 ? (n - 1) * gap : 0);
  const viewBox = [-(y1 - y0) * k - PAD, -PAD, width, height + 2 * PAD + SLAB_THICKNESS].map(round).join(" ");
  return {
    levels,
    viewBox,
    toPoints: (parts, level) => parts.map((p) => project(outline(p), level.y)),
  };
}
