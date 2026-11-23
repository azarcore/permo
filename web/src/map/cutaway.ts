// The cutaway (exploded) layout of the 3D view: each level is lifted by a
// gap so every level can be seen. Pure functions in server coordinates
// (metres, z up); no three.js here, so the main bundle may import it.

import type { Shape } from "../api/events";
import { bounds3, zOnSheet, type PlanSheet } from "./plan";

/** Extra air between exploded levels. */
export const LEVEL_GAP_M = 3;

/** The level sheets, lowest first. */
function levelsUp(sheets: readonly PlanSheet[]): PlanSheet[] {
  return sheets.filter((s) => s.level !== null).sort((a, b) => a.zMin - b.zMin);
}

/**
 * Space id → added z (m). The n-th level from the bottom (0-based), its
 * rooms included, adds n × LEVEL_GAP_M; spaces on no level add 0.
 */
export function explodedOffsets(sheets: readonly PlanSheet[]): Map<string, number> {
  const out = new Map<string, number>();
  for (const sheet of sheets) {
    if (sheet.level === null) for (const r of sheet.rooms) out.set(r.space.id, 0);
  }
  levelsUp(sheets).forEach((sheet, n) => {
    const dz = n * LEVEL_GAP_M;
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
 * The shape's plan outline as a solid from `zMin` to `zMax`: a floor slab
 * under a level, or a thin plate for a room that holds others. A sphere
 * becomes a cylinder of its radius.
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
