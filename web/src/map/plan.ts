// Plan geometry: the top-down view of the site model, one sheet per level.
// Pure functions, in model coordinates (metres, y up); the view flips y.

import type { Shape } from "../api/events";
import type { SpaceView } from "../api/queries";
import { groupByLevel } from "./SpaceList";

export type PlanPart =
  | { kind: "rect"; x: number; y: number; w: number; h: number }
  | { kind: "poly"; points: [number, number][] }
  | { kind: "circle"; cx: number; cy: number; r: number };

export interface Bounds3 {
  min: [number, number, number];
  max: [number, number, number];
}

/** The shape seen from above; unions are flattened, in order. */
export function projectShape(shape: Shape): PlanPart[] {
  switch (shape.type) {
    case "box":
      return [
        {
          kind: "rect",
          x: shape.min.x,
          y: shape.min.y,
          w: shape.max.x - shape.min.x,
          h: shape.max.y - shape.min.y,
        },
      ];
    case "prism":
      return [{ kind: "poly", points: shape.polygon.map(([x, y]) => [x, y]) }];
    case "cylinder":
      return [{ kind: "circle", cx: shape.center[0], cy: shape.center[1], r: shape.radius }];
    case "sphere":
      return [{ kind: "circle", cx: shape.center.x, cy: shape.center.y, r: shape.radius }];
    case "union":
      return shape.parts.flatMap(projectShape);
  }
}

const NONE: Bounds3 = {
  min: [Infinity, Infinity, Infinity],
  max: [-Infinity, -Infinity, -Infinity],
};

function merge(a: Bounds3, b: Bounds3): Bounds3 {
  return {
    min: [Math.min(a.min[0], b.min[0]), Math.min(a.min[1], b.min[1]), Math.min(a.min[2], b.min[2])],
    max: [Math.max(a.max[0], b.max[0]), Math.max(a.max[1], b.max[1]), Math.max(a.max[2], b.max[2])],
  };
}

export function bounds3(shape: Shape): Bounds3 {
  switch (shape.type) {
    case "box":
      return { min: [shape.min.x, shape.min.y, shape.min.z], max: [shape.max.x, shape.max.y, shape.max.z] };
    case "prism": {
      const xs = shape.polygon.map((p) => p[0]);
      const ys = shape.polygon.map((p) => p[1]);
      return {
        min: [Math.min(...xs), Math.min(...ys), shape.z_min],
        max: [Math.max(...xs), Math.max(...ys), shape.z_max],
      };
    }
    case "cylinder": {
      const [cx, cy] = shape.center;
      const r = shape.radius;
      return { min: [cx - r, cy - r, shape.z_min], max: [cx + r, cy + r, shape.z_max] };
    }
    case "sphere": {
      const { x, y, z } = shape.center;
      const r = shape.radius;
      return { min: [x - r, y - r, z - r], max: [x + r, y + r, z + r] };
    }
    case "union":
      return shape.parts.map(bounds3).reduce(merge, NONE);
  }
}

/** Plan-view (x, y) bounds of some parts: [minX, minY, maxX, maxY]. */
export function partsBounds(parts: readonly PlanPart[]): [number, number, number, number] {
  let b: [number, number, number, number] = [Infinity, Infinity, -Infinity, -Infinity];
  const add = (x0: number, y0: number, x1: number, y1: number) => {
    b = [Math.min(b[0], x0), Math.min(b[1], y0), Math.max(b[2], x1), Math.max(b[3], y1)];
  };
  for (const p of parts) {
    if (p.kind === "rect") add(p.x, p.y, p.x + p.w, p.y + p.h);
    else if (p.kind === "circle") add(p.cx - p.r, p.cy - p.r, p.cx + p.r, p.cy + p.r);
    else for (const [x, y] of p.points) add(x, y, x, y);
  }
  return b;
}

export interface PlanRoom {
  space: SpaceView;
  parts: PlanPart[];
  depth: number;
}

export interface PlanSheet {
  /** null: the spaces on no level ("Other"). */
  level: SpaceView | null;
  /** The level's own shape; [] for Other. */
  outline: PlanPart[];
  /** The level's own floor and ceiling (the datum); for Other, its rooms' range. */
  zMin: number;
  zMax: number;
  /** Everything on the sheet, rooms included: the range volumes are drawn against. */
  drawMin: number;
  drawMax: number;
  /** Parents before children. */
  rooms: PlanRoom[];
}

/** How many non-level ancestors `space` has. */
function depthOf(space: SpaceView, byId: ReadonlyMap<string, SpaceView>): number {
  const seen = new Set<string>([space.id]);
  let depth = 0;
  let at = space.parent == null ? undefined : byId.get(space.parent);
  while (at !== undefined && !seen.has(at.id)) {
    seen.add(at.id);
    if (!at.level) depth += 1;
    at = at.parent == null ? undefined : byId.get(at.parent);
  }
  return depth;
}

/** One sheet per level, the highest first, then "Other" (if any). */
export function planSheets(spaces: readonly SpaceView[]): PlanSheet[] {
  const byId = new Map(spaces.map((s) => [s.id, s]));
  const sheets: PlanSheet[] = [];
  for (const g of groupByLevel(spaces)) {
    const level = g.level === null ? null : (byId.get(g.level) ?? null);
    const rooms: PlanRoom[] = g.spaces
      .filter((s) => !s.level)
      .map((s) => ({ space: s, parts: projectShape(s.shape), depth: depthOf(s, byId) }));
    rooms.sort((a, b) => a.depth - b.depth); // stable: model order within a depth
    if (level === null && rooms.length === 0) continue;
    const own = level === null ? NONE : bounds3(level.shape);
    const all = rooms.reduce((acc, r) => merge(acc, bounds3(r.space.shape)), own);
    sheets.push({
      level,
      outline: level === null ? [] : projectShape(level.shape),
      zMin: level === null ? all.min[2] : own.min[2],
      zMax: level === null ? all.max[2] : own.max[2],
      drawMin: all.min[2],
      drawMax: all.max[2],
      rooms,
    });
  }
  const zTop = (s: PlanSheet) => s.zMin;
  const levels = sheets.filter((s) => s.level !== null).sort((a, b) => zTop(b) - zTop(a));
  return [...levels, ...sheets.filter((s) => s.level === null)];
}

/**
 * The sheet with only `rooms` on it. The "Other" sheet's range follows its
 * rooms, so it is taken again from the ones left; a level keeps its own.
 */
export function withRooms(sheet: PlanSheet, rooms: PlanRoom[]): PlanSheet {
  if (sheet.level !== null) return { ...sheet, rooms };
  const all = rooms.reduce((acc, r) => merge(acc, bounds3(r.space.shape)), NONE);
  return { ...sheet, rooms, zMin: all.min[2], zMax: all.max[2], drawMin: all.min[2], drawMax: all.max[2] };
}

/** The ids of spaces that are the parent of another space (containers). */
export function parentIds(spaces: readonly SpaceView[]): Set<string> {
  return new Set(spaces.flatMap((s) => (s.parent == null ? [] : [s.parent])));
}

/**
 * The site's rooms, as the plans and the mini-map draw them: spaces that
 * are not levels, not containers (the parent of another space), and on a
 * level. The levels in model order. The one "space" set every count uses
 * (the sidebar's site card, the Overview's map summary).
 */
export function roomSpaces(spaces: readonly SpaceView[]): SpaceView[] {
  const parents = parentIds(spaces);
  return groupByLevel(spaces)
    .filter((g) => g.level !== null)
    .flatMap((g) => g.spaces)
    .filter((s) => !s.level && !parents.has(s.id));
}

/** Whether a volume overlaps the floor-to-ceiling range of more than one level. */
export function spansLevels(shape: Shape, sheets: readonly PlanSheet[]): boolean {
  const b = bounds3(shape);
  return (
    sheets.filter((l) => l.level !== null && zOnSheet(l.zMin, l.zMax, b.min[2], b.max[2])).length > 1
  );
}

/** Closed intervals on all three axes: touching counts. */
export function overlaps(a: Bounds3, b: Bounds3): boolean {
  return [0, 1, 2].every((i) => (a.min[i] ?? 0) <= (b.max[i] ?? 0) && (b.min[i] ?? 0) <= (a.max[i] ?? 0));
}

/**
 * Positive-volume overlap: open intervals on every axis, so touching faces
 * don't count; on an axis where either box is flat, the closed intervals.
 */
function overlapsInside(a: Bounds3, b: Bounds3): boolean {
  return [0, 1, 2].every((i) => {
    const [a0, a1, b0, b1] = [a.min[i] ?? 0, a.max[i] ?? 0, b.min[i] ?? 0, b.max[i] ?? 0];
    return a0 === a1 || b0 === b1 ? a0 <= b1 && b0 <= a1 : a0 < b1 && b0 < a1;
  });
}

/**
 * Rooms `volume` overlaps with positive volume (touching faces don't count):
 * level order, then model order. Levels and containers (spaces that hold
 * another space) are not rooms.
 */
export function roomsOverlapping(volume: Shape, spaces: readonly SpaceView[]): SpaceView[] {
  const box = bounds3(volume);
  const parents = new Set(spaces.map((s) => s.parent).filter((p): p is string => p !== null && p !== undefined));
  return groupByLevel(spaces)
    .flatMap((g) => g.spaces)
    .filter((s) => !s.level && !parents.has(s.id) && overlapsInside(box, bounds3(s.shape)));
}

/**
 * Whether a volume spanning [vMin, vMax] is drawn on a sheet spanning
 * [sheetMin, sheetMax]: positive-length overlap, so touching a boundary
 * doesn't count; a zero-height volume counts where the closed range holds it.
 */
export function zOnSheet(sheetMin: number, sheetMax: number, vMin: number, vMax: number): boolean {
  if (vMin === vMax) return vMin >= sheetMin && vMin <= sheetMax;
  return Math.min(vMax, sheetMax) > Math.max(vMin, sheetMin);
}

const BARS = [1, 2, 5, 10, 20] as const;

/** The bar length closest to a fifth of the sheet width. */
export function scaleBarMetres(sheetWidthM: number): 1 | 2 | 5 | 10 | 20 {
  const target = sheetWidthM / 5;
  let best: 1 | 2 | 5 | 10 | 20 = 1;
  for (const b of BARS) if (Math.abs(b - target) < Math.abs(best - target)) best = b;
  return best;
}

/** A level's floor height as a drawing datum: "±0.00 m", "+4.20 m". */
export function datumLabel(zMin: number): string {
  const v = Math.abs(zMin) < 0.005 ? 0 : zMin;
  const sign = v === 0 ? "±" : v > 0 ? "+" : "-";
  return `${sign}${Math.abs(v).toFixed(2)} m`;
}

