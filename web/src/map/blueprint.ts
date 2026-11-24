// Drawing details of the 3D blueprint: dimension lines, column lines and the
// north arrow's angle. Pure functions in server coordinates (x east, y north,
// z up; metres); no three.js here, so tests and the main bundle may import it.

import type { Shape } from "../api/events";
import { bounds3 } from "./plan";

type Point3 = [number, number, number];

/** A length in metres to one decimal: 24 → "24.0 m". */
export function metres(m: number): string {
  return `${m.toFixed(1)} m`;
}

export interface Footprint {
  minX: number;
  minY: number;
  maxX: number;
  maxY: number;
}

/** The plan bounding box of the shapes; null when there are none. */
export function footprintOf(shapes: readonly Shape[]): Footprint | null {
  const boxes = shapes.map((shape) => bounds3(shape));
  if (boxes.length === 0) return null;
  return {
    minX: Math.min(...boxes.map((b) => b.min[0])),
    minY: Math.min(...boxes.map((b) => b.min[1])),
    maxX: Math.max(...boxes.map((b) => b.max[0])),
    maxY: Math.max(...boxes.map((b) => b.max[1])),
  };
}

/**
 * Two dimension lines at height `z`: the width along the minY (front) edge
 * and the depth along the maxX (right) edge, each labelled in metres.
 */
export function dimensionLines(fp: Footprint, z: number): { from: Point3; to: Point3; label: string }[] {
  return [
    { from: [fp.minX, fp.minY, z], to: [fp.maxX, fp.minY, z], label: metres(fp.maxX - fp.minX) },
    { from: [fp.maxX, fp.minY, z], to: [fp.maxX, fp.maxY, z], label: metres(fp.maxY - fp.minY) },
  ];
}

/** Vertical lines at the four footprint corners, or none below two levels. */
export function columnLines(
  fp: Footprint,
  zBottom: number,
  zTop: number,
  levels: number,
): { from: Point3; to: Point3 }[] {
  if (levels < 2) return [];
  const corners: [number, number][] = [
    [fp.minX, fp.minY],
    [fp.maxX, fp.minY],
    [fp.maxX, fp.maxY],
    [fp.minX, fp.maxY],
  ];
  return corners.map(([x, y]) => ({ from: [x, y, zBottom], to: [x, y, zTop] }));
}

/** Degrees clockwise from screen-up of the vector a → b, in canvas pixels (y down). */
export function screenAngle(a: { x: number; y: number }, b: { x: number; y: number }): number {
  const deg = (Math.atan2(b.x - a.x, a.y - b.y) * 180) / Math.PI;
  return (deg + 360) % 360;
}
