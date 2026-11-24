// The cutaway (exploded) layout of the 3D view: each level is lifted by a
// gap so every level can be seen. Pure functions in server coordinates
// (metres, z up); no three.js here, so the main bundle may import it.

import type { Shape } from "../api/events";
import type { SpaceView } from "../api/queries";
import { bounds3, datumLabel, parentIds, planSheets, spansLevels, zOnSheet, type PlanSheet } from "./plan";

/** The least extra air between exploded levels. */
export const LEVEL_GAP_M = 3;
/** The gap as a share of the building's larger plan side, so it shows at any size. */
export const LEVEL_GAP_SHARE = 0.3;

/** The level sheets, lowest first. */
function levelsUp(sheets: readonly PlanSheet[]): PlanSheet[] {
  return sheets.filter((s) => s.level !== null).sort((a, b) => a.zMin - b.zMin);
}

/**
 * The air between exploded levels: max(LEVEL_GAP_M, LEVEL_GAP_SHARE × the
 * larger plan side of the largest level). LEVEL_GAP_M when there are no levels.
 */
export function levelGap(sheets: readonly PlanSheet[]): number {
  let side = 0;
  for (const s of sheets) {
    if (s.level === null) continue;
    const b = bounds3(s.level.shape);
    side = Math.max(side, b.max[0] - b.min[0], b.max[1] - b.min[1]);
  }
  return Math.max(LEVEL_GAP_M, LEVEL_GAP_SHARE * side);
}

/**
 * Space id → added z (m). The n-th level from the bottom (0-based), its
 * rooms included, adds n × levelGap(sheets); spaces on no level add 0.
 */
export function explodedOffsets(sheets: readonly PlanSheet[]): Map<string, number> {
  const out = new Map<string, number>();
  for (const sheet of sheets) {
    if (sheet.level === null) for (const r of sheet.rooms) out.set(r.space.id, 0);
  }
  const gap = levelGap(sheets);
  levelsUp(sheets).forEach((sheet, n) => {
    const dz = n * gap;
    if (sheet.level !== null) out.set(sheet.level.id, dz);
    for (const r of sheet.rooms) out.set(r.space.id, dz);
  });
  return out;
}

/**
 * The level sheet a volume (a permit or an area) is drawn with: the lowest
 * level whose own floor-to-ceiling range it overlaps (as the plans decide),
 * or null when it meets none.
 */
export function sheetForVolume(volume: Shape, sheets: readonly PlanSheet[]): PlanSheet | null {
  const b = bounds3(volume);
  return levelsUp(sheets).find((s) => zOnSheet(s.zMin, s.zMax, b.min[2], b.max[2])) ?? null;
}

/** The added z of a volume: its level's offset, 0 when on no level. */
export function offsetForVolume(
  volume: Shape,
  sheets: readonly PlanSheet[],
  offsets: ReadonlyMap<string, number>,
): number {
  const sheet = sheetForVolume(volume, sheets);
  return sheet?.level == null ? 0 : (offsets.get(sheet.level.id) ?? 0);
}

/**
 * The shape's plan outline as a solid from `zMin` to `zMax` (used for the
 * floor slab under a level). A sphere becomes a cylinder of its radius.
 */
export function footprint(shape: Shape, zMin: number, zMax: number): Shape {
  switch (shape.type) {
    case "box":
      return { type: "box", min: { ...shape.min, z: zMin }, max: { ...shape.max, z: zMax } };
    case "prism":
      return { type: "prism", polygon: shape.polygon, z_min: zMin, z_max: zMax };
    case "cylinder":
      return { type: "cylinder", center: shape.center, radius: shape.radius, z_min: zMin, z_max: zMax };
    case "sphere":
      return {
        type: "cylinder",
        center: [shape.center.x, shape.center.y],
        radius: shape.radius,
        z_min: zMin,
        z_max: zMax,
      };
    case "union":
      return { type: "union", parts: shape.parts.map((p) => footprint(p, zMin, zMax)) };
  }
}

/** Thickness of a floor slab, under the level's floor. */
export const SLAB_M = 0.15;

export interface CutawaySlab {
  /** The level's space id (a click on the slab selects it). */
  id: string;
  name: string;
  datum: string;
  /** The slab solid, before lifting. */
  shape: Shape;
  /** Added z (m). */
  dz: number;
  /** The level's four plan corners at its lifted floor (server x, y, z): label anchors. */
  corners: [number, number, number][];
}

export interface CutawayRoom {
  space: SpaceView;
  dz: number;
  /** Drawn as edges only, with no fill and not clickable: a space that holds others. */
  edgesOnly: boolean;
}

export interface CutawayLayout {
  /** Every sheet (offsets and volumes are placed against all levels). */
  sheets: PlanSheet[];
  /** The shown sheets: one level, or all with "Other". */
  shown: PlanSheet[];
  offsets: Map<string, number>;
  /** Highest level first; "Other" has none. */
  slabs: CutawaySlab[];
  rooms: CutawayRoom[];
}

/** The exploded model: slabs and rooms, lifted, for one level (id) or all (null). */
export function cutawayLayout(spaces: readonly SpaceView[], level: string | null): CutawayLayout {
  const sheets = planSheets(spaces);
  const offsets = explodedOffsets(sheets);
  const shown = sheets.filter((s) => level === null || s.level?.id === level);
  const parents = parentIds(spaces);
  const slabs: CutawaySlab[] = [];
  const rooms: CutawayRoom[] = [];
  for (const sheet of shown) {
    const dz = sheet.level === null ? 0 : (offsets.get(sheet.level.id) ?? 0);
    if (sheet.level !== null) {
      slabs.push({
        id: sheet.level.id,
        name: sheet.level.name,
        datum: datumLabel(sheet.zMin),
        shape: footprint(sheet.level.shape, sheet.zMin - SLAB_M, sheet.zMin),
        dz,
        corners: slabCorners(sheet, offsets),
      });
    }
    for (const r of sheet.rooms) {
      // On no level and across several levels (a building): it would wrap the
      // unexploded floors, so it is not drawn (the list and panel still have it).
      if (sheet.level === null && spansLevels(r.space.shape, sheets)) continue;
      rooms.push({ space: r.space, dz: offsets.get(r.space.id) ?? 0, edgesOnly: parents.has(r.space.id) });
    }
  }
  return { sheets, shown, offsets, slabs, rooms };
}

/**
 * A level's label anchors (server x, y, z): its four plan corners at the top
 * of its own slab, i.e. its floor lifted by its own offset.
 */
export function slabCorners(sheet: PlanSheet, offsets: ReadonlyMap<string, number>): [number, number, number][] {
  if (sheet.level === null) return [];
  const b = bounds3(sheet.level.shape);
  const z = sheet.zMin + (offsets.get(sheet.level.id) ?? 0);
  return [
    [b.min[0], b.min[1], z],
    [b.max[0], b.min[1], z],
    [b.max[0], b.max[1], z],
    [b.min[0], b.max[1], z],
  ];
}

/** Server (x, y, z), z up, into three's frame (x, z, -y), y up; as shapes.ts turns geometry. */
export function toThree([x, y, z]: readonly [number, number, number]): [number, number, number] {
  return [x, z, -y];
}

/**
 * Where a label goes, in canvas pixels from its top-left: the leftmost of the
 * projected anchors (normalised device coordinates) that is in view depth-wise;
 * null when none is.
 */
export function labelPoint(
  ndc: readonly { x: number; y: number; z: number }[],
  width: number,
  height: number,
): { x: number; y: number } | null {
  let best: { x: number; y: number } | null = null;
  for (const p of ndc) {
    if (p.z < -1 || p.z > 1) continue;
    const x = ((p.x + 1) / 2) * width;
    const y = ((1 - p.y) / 2) * height;
    if (best === null || x < best.x) best = { x, y };
  }
  return best;
}

/** The canvas facts `labelAnchor` also needs to keep a label's y in view. */
export interface AnchorFrame {
  /** Canvas height, px. */
  height: number;
  /** The label's own height, px (its y is its middle). */
  labelHeight: number;
  /** A box in the canvas's top-left corner (the north arrow) the label must stay clear of. */
  avoid?: { w: number; h: number };
}

/**
 * Where a label goes so it stays inside the canvas: its right edge sits at
 * the point, unless that would put its left edge under `pad` px, in which
 * case it moves right until it clears the pad. With a `frame`, y is also kept
 * `pad` px inside the top and bottom, and a label that would cover the
 * `avoid` box is pushed just below it.
 */
export function labelAnchor(
  point: { x: number; y: number },
  labelWidth: number,
  pad = 8,
  frame?: AnchorFrame,
): { x: number; y: number } {
  const x = Math.max(point.x, labelWidth + pad);
  if (frame === undefined) return { x, y: point.y };
  const half = frame.labelHeight / 2;
  let y = point.y;
  if (frame.avoid !== undefined && x - labelWidth < frame.avoid.w && y - half < frame.avoid.h) {
    y = frame.avoid.h + half;
  }
  y = Math.min(Math.max(y, half + pad), frame.height - half - pad);
  return { x, y };
}

/** Whether a centred label is drawn: not when its point is over half its width outside the canvas. */
export function centredLabelShown(x: number, labelWidth: number, canvasWidth: number): boolean {
  return x >= -labelWidth / 2 && x <= canvasWidth + labelWidth / 2;
}

/**
 * The x (canvas px) a label centred on `x` is drawn at, moved just enough to
 * keep it `pad` px inside both edges; centred when it is wider than the canvas.
 */
export function centredLabelX(x: number, labelWidth: number, canvasWidth: number, pad = 8): number {
  const half = labelWidth / 2;
  if (labelWidth + 2 * pad >= canvasWidth) return canvasWidth / 2;
  return Math.min(Math.max(x, half + pad), canvasWidth - half - pad);
}
